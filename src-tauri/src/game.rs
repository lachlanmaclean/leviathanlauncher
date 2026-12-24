//! Installing, updating and starting the game.
use crate::paths::{root, GAME_EXE};
use crate::releases::{self, Asset};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

pub fn dir() -> PathBuf {
    root().join("game")
}

/// The installed build number, if the game is really there.
pub fn installed() -> Option<String> {
    if !dir().join(GAME_EXE).is_file() {
        return None;
    }
    let text = fs::read_to_string(dir().join("build.txt")).ok()?;
    Some(text.trim().to_string())
}

/// Puts a finished download in place. The old game is only removed once the new one is in.
pub fn install(zip: &Path, tag: &str, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let staging = root().join("staging");
    let old = root().join("game_old");
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir_all(&old);
    extract(zip, &staging, progress)?;
    if !staging.join(GAME_EXE).is_file() {
        return Err("The download does not contain the game".into());
    }
    fs::write(staging.join("build.txt"), tag).map_err(|e| e.to_string())?;
    swap(&staging, &dir(), &old)?;
    let _ = fs::remove_dir_all(&old);
    let _ = fs::remove_file(zip);
    Ok(())
}

fn swap(new: &Path, live: &Path, old: &Path) -> Result<(), String> {
    let had = live.exists();
    if had {
        fs::rename(live, old).map_err(|_| "Close the game, then update again".to_string())?;
    }
    if let Err(e) = fs::rename(new, live) {
        if had {
            let _ = fs::rename(old, live);
        }
        return Err(format!("Could not put the new build in place ({e})"));
    }
    Ok(())
}

fn extract(zip: &Path, into: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let bad = |e: zip::result::ZipError| format!("The download could not be opened ({e})");
    let mut archive = zip::ZipArchive::new(File::open(zip).map_err(|e| e.to_string())?).map_err(bad)?;
    let mut total = 0;
    for i in 0..archive.len() {
        total += archive.by_index(i).map_err(bad)?.size();
    }
    let mut done = 0;
    let mut block = vec![0u8; 1 << 20];
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(bad)?;
        let name = entry.enclosed_name().ok_or("The download holds an unsafe path")?;
        let path = into.join(name);
        if entry.is_dir() {
            fs::create_dir_all(&path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut file = File::create(&path).map_err(|e| e.to_string())?;
        loop {
            let read = entry.read(&mut block).map_err(|e| format!("Unpacking failed ({e})"))?;
            if read == 0 {
                break;
            }
            file.write_all(&block[..read]).map_err(|e| format!("Unpacking failed, check free disk space ({e})"))?;
            done += read as u64;
            progress(done, total);
        }
    }
    Ok(())
}

pub fn download_path(asset: &Asset) -> PathBuf {
    // The name comes from the release list; keep only its last part.
    let name = Path::new(&asset.name).file_name().unwrap_or_default();
    root().join("downloads").join(name)
}

pub fn update(tag: &str, asset: &Asset, progress: &dyn Fn(&str, u64, u64)) -> Result<(), String> {
    fs::create_dir_all(root()).map_err(|e| e.to_string())?;
    // Two launchers must not write the same files. Freed when the file closes.
    let lock = File::create(root().join("update.lock")).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => "Another Windows account installed the game, so update it from that account".to_string(),
        _ => e.to_string(),
    })?;
    lock.try_lock().map_err(|_| "Another launcher is already updating".to_string())?;
    let zip = download_path(asset);
    if !zip.is_file() {
        releases::download(asset, &zip, &|done, total| progress("download", done, total))?;
    }
    let result = install(&zip, tag, &|done, total| progress("install", done, total));
    if result.is_err() && releases::sha256_of(&zip).ok() != asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(str::to_string) {
        let _ = fs::remove_file(&zip);
    }
    result
}

/// Starts the game. `ticket` is for signed-in play, once the game and server check it.
pub fn start(ticket: Option<String>) -> Result<Child, String> {
    let mut command = Command::new(dir().join(GAME_EXE));
    command.current_dir(dir()).env_remove("LEVIATHAN_TICKET");
    if let Some(ticket) = ticket {
        command.env("LEVIATHAN_TICKET", ticket);
    }
    command.spawn().map_err(|e| format!("The game would not start ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn swap_replaces_and_keeps_old_on_failure() {
        let root = std::env::temp_dir().join(format!("lev-swap-{}", std::process::id()));
        let (new, live, old) = (root.join("new"), root.join("live"), root.join("old"));
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("v"), "1").unwrap();
        assert!(swap(&new, &live, &old).is_err());
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "1");
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("v"), "2").unwrap();
        swap(&new, &live, &old).unwrap();
        assert_eq!(fs::read_to_string(live.join("v")).unwrap(), "2");
        fs::remove_dir_all(root).unwrap();
    }
}
