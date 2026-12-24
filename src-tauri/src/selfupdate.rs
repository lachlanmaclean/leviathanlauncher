//! The launcher replaces itself by renaming: Windows lets a running program be renamed, not overwritten.
//! The old copy stays until the new one reports that its screen is up, and comes back if it never does.
//! Installed in Program Files, only the two file moves run as administrator (Windows asks first).
//! The download and the new launcher itself never do.
use crate::paths::data;
use crate::releases::{self, Asset};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const HEALTH_WAIT: Duration = Duration::from_secs(45);

fn health_file() -> PathBuf {
    data().join("launcher-healthy.txt")
}
fn bad_file() -> PathBuf {
    data().join("launcher-bad.txt")
}
fn old_of(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

pub fn skipped(version: &semver::Version) -> bool {
    fs::read_to_string(bad_file()).is_ok_and(|bad| bad.trim() == version.to_string())
}

/// Swaps `new` in for `exe`, leaving the previous one beside it.
fn replace(exe: &Path, new: &Path) -> Result<(), String> {
    let old = old_of(exe);
    let _ = fs::remove_file(&old);
    fs::rename(exe, &old).map_err(|e| format!("Could not move the old launcher ({e})"))?;
    if let Err(e) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(format!("Could not place the new launcher ({e})"));
    }
    Ok(())
}

fn restore(exe: &Path) -> Result<(), String> {
    let failed = exe.with_extension("failed");
    let _ = fs::remove_file(&failed);
    fs::rename(exe, &failed).map_err(|e| e.to_string())?;
    fs::rename(old_of(exe), exe).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&failed);
    Ok(())
}

/// Copies the download beside the launcher and swaps it in, if the copy still matches its checksum.
fn place(exe: &Path, source: &Path, sha: &str) -> Result<(), String> {
    let new = exe.with_extension("new");
    fs::copy(source, &new).map_err(|e| format!("Could not copy the new launcher ({e})"))?;
    if releases::sha256_of(&new)? != sha {
        let _ = fs::remove_file(&new);
        return Err("The new launcher changed after it was checked".into());
    }
    replace(exe, &new)
}

/// False in Program Files, unless running as administrator.
fn writable(exe: &Path) -> bool {
    let probe = exe.with_extension("write-test");
    let ok = fs::write(&probe, b"").is_ok();
    let _ = fs::remove_file(probe);
    ok
}

/// Runs this same program as administrator to do one file step.
fn elevated(exe: &Path, args: &[&std::ffi::OsStr]) -> Result<(), String> {
    let status = runas::Command::new(exe).args(args).gui(true).show(false).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err("The launcher needs your approval to update itself".into()),
    }
}

/// The administrator side of `elevated`. Gives the exit code if this run was for that.
pub fn run_file_step() -> Option<i32> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let step = args.first()?.to_str()?;
    if step != "--swap" && step != "--restore" {
        return None;
    }
    let Ok(exe) = std::env::current_exe() else { return Some(1) };
    let result = match (step, args.get(1), args.get(2).and_then(|s| s.to_str())) {
        ("--swap", Some(source), Some(sha)) => place(&exe, Path::new(source), sha),
        // Elevated after the swap, this is the new launcher putting the previous one back.
        ("--restore", _, _) => restore(&exe),
        _ => Err("Missing details".into()),
    };
    Some(if result.is_ok() { 0 } else { 1 })
}

/// Returns once the new launcher is running well, so this one can close.
pub fn apply(version: &semver::Version, asset: &Asset, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let download = data().join("launcher-update.exe");
    releases::download(asset, &download, progress)?;
    let sha = releases::sha256_of(&download)?;
    let direct = writable(&exe);
    fs::create_dir_all(data()).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(health_file());
    if direct {
        place(&exe, &download, &sha)?;
    } else {
        elevated(&exe, &["--swap".as_ref(), download.as_os_str(), sha.as_ref()])?;
    }
    let _ = fs::remove_file(&download);
    let child = Command::new(&exe).arg("--updated").spawn();
    let healthy = match child {
        Ok(mut child) => {
            let start = Instant::now();
            loop {
                if health_file().exists() {
                    break true;
                }
                if !matches!(child.try_wait(), Ok(None)) || start.elapsed() > HEALTH_WAIT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        Err(_) => false,
    };
    if healthy {
        // A release labelled with a version it is not would be fetched again on every start.
        if fs::read_to_string(health_file()).is_ok_and(|v| v != version.to_string()) {
            let _ = fs::write(bad_file(), version.to_string());
        }
        return Ok(());
    }
    let _ = fs::write(bad_file(), version.to_string());
    if direct {
        restore(&exe)?;
    } else {
        elevated(&exe, &["--restore".as_ref()])?;
    }
    Err(format!("Launcher {version} would not start, so the previous one was kept"))
}

/// True in the run that directly follows an update.
pub fn just_updated() -> bool {
    std::env::args().any(|a| a == "--updated")
}

/// Called once the screen is working.
pub fn report_healthy() {
    if just_updated() {
        let _ = fs::write(health_file(), env!("CARGO_PKG_VERSION"));
    }
}

/// Removes the previous launcher on a later, ordinary start.
pub fn tidy() {
    if just_updated() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(old_of(&exe));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn place_checks_the_copy() {
        let root = std::env::temp_dir().join(format!("lev-place-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let (exe, source) = (root.join("l.exe"), root.join("download"));
        fs::write(&exe, "1").unwrap();
        fs::write(&source, "2").unwrap();
        assert!(place(&exe, &source, "not-the-checksum").is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        place(&exe, &source, &releases::sha256_of(&source).unwrap()).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "2");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn replace_and_restore() {
        let root = std::env::temp_dir().join(format!("lev-self-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let (exe, new) = (root.join("l.exe"), root.join("l.new"));
        fs::write(&exe, "1").unwrap();
        assert!(replace(&exe, &new).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        fs::write(&new, "2").unwrap();
        replace(&exe, &new).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "2");
        restore(&exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        fs::remove_dir_all(root).unwrap();
    }
}
