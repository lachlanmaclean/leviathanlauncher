//! What is published on GitHub, and verified downloads of it.
use crate::paths::debug_env;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

// Game builds are published in one repository, launcher updates in the launcher's own.
const GAME_API: &str = "https://api.github.com/repos/lachlanmaclean/leviathandistribution/releases?per_page=30";
const LAUNCHER_API: &str = "https://api.github.com/repos/lachlanmaclean/leviathanlauncher/releases?per_page=30";

#[derive(Deserialize, Clone, Debug)]
pub struct Release {
    pub tag_name: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub digest: Option<String>,
    pub browser_download_url: String,
}

fn published(releases: &[Release]) -> Vec<&Release> {
    let mut list: Vec<&Release> = releases.iter().filter(|r| !r.draft && !r.prerelease).collect();
    // ISO dates sort as text.
    list.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    list
}

fn is_game(name: &str) -> bool {
    name.starts_with("Leviathan-Protocol") && name.ends_with("Windows-x64.zip")
}

/// The newest release that carries a game. The tag is the build number shown to players.
pub fn latest_game(releases: &[Release]) -> Option<(&Release, &Asset)> {
    published(releases).into_iter().find_map(|r| r.assets.iter().find(|a| is_game(&a.name)).map(|a| (r, a)))
}

pub fn game_releases(releases: &[Release]) -> Vec<&Release> {
    published(releases).into_iter().filter(|r| r.assets.iter().any(|a| is_game(&a.name))).collect()
}

/// The highest "Leviathan-Launcher-1.2.3.exe" attached to any published release.
pub fn latest_launcher(releases: &[Release]) -> Option<(semver::Version, &Asset)> {
    published(releases)
        .into_iter()
        .flat_map(|r| r.assets.iter())
        .filter_map(|a| {
            let version = a.name.strip_prefix("Leviathan-Launcher-")?.strip_suffix(".exe")?;
            Some((semver::Version::parse(version).ok()?, a))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

pub fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .user_agent("leviathan-launcher")
        .connect_timeout(Duration::from_secs(10))
        // Downloads are large, so only a stalled read ends them.
        .timeout(None::<Duration>)
        .build()
        .map_err(|e| e.to_string())
}

fn is_launcher(name: &str) -> bool {
    name.starts_with("Leviathan-Launcher-")
}

/// Takes only game files from the game repository and only launcher files from the launcher's.
fn combine(mut games: Vec<Release>, mut launchers: Vec<Release>) -> Vec<Release> {
    games.iter_mut().for_each(|r| r.assets.retain(|a| !is_launcher(&a.name)));
    launchers.iter_mut().for_each(|r| r.assets.retain(|a| is_launcher(&a.name)));
    games.append(&mut launchers);
    games
}

pub fn fetch() -> Result<Vec<Release>, String> {
    // A test's pretend server stands in for both repositories.
    if let Some(url) = debug_env("LEVIATHAN_LAUNCHER_API") {
        return fetch_from(&url);
    }
    // Without the launcher's list the game must still play, only the self-update waits.
    Ok(combine(fetch_from(GAME_API)?, fetch_from(LAUNCHER_API).unwrap_or_default()))
}

fn fetch_from(url: &str) -> Result<Vec<Release>, String> {
    let response = client()?
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .map_err(|e| format!("No connection to the release server ({e})"))?;
    if !response.status().is_success() {
        return Err(format!("The release server answered {}", response.status()));
    }
    response.json().map_err(|e| format!("Unreadable release list ({e})"))
}

fn allowed(url: &str) -> bool {
    url.starts_with("https://github.com/") || (cfg!(debug_assertions) && url.starts_with("http://127.0.0.1:"))
}

pub fn sha256_of(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut block).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        hash.update(&block[..read]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads to `dest`, carrying on from a part file, and only keeps it if size and checksum match.
pub fn download(asset: &Asset, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let expected = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .ok_or("The release has no checksum, so it cannot be verified")?
        .to_ascii_lowercase();
    if !allowed(&asset.browser_download_url) {
        return Err("The release points outside GitHub".into());
    }
    let part = dest.with_extension("part");
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > asset.size {
        let _ = fs::remove_file(&part);
        have = 0;
    }
    if have < asset.size {
        let mut request = client()?.get(&asset.browser_download_url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut response = request.send().map_err(|e| format!("Download failed ({e})"))?;
        let resumed = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if !response.status().is_success() {
            return Err(format!("Download failed: {}", response.status()));
        }
        if !resumed {
            have = 0;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .map_err(|e| e.to_string())?;
        let mut block = vec![0u8; 256 * 1024];
        let mut told = Instant::now();
        progress(have, asset.size);
        loop {
            let read = response.read(&mut block).map_err(|e| format!("Download interrupted ({e})"))?;
            if read == 0 {
                break;
            }
            file.write_all(&block[..read]).map_err(|e| format!("Could not write the download ({e})"))?;
            have += read as u64;
            if told.elapsed() > Duration::from_millis(150) {
                progress(have, asset.size);
                told = Instant::now();
            }
        }
        if have < asset.size {
            return Err("Download interrupted. Try again to carry on.".into());
        }
    }
    progress(asset.size, asset.size);
    if have != asset.size || sha256_of(&part)? != expected {
        let _ = fs::remove_file(&part);
        return Err("The download was damaged and has been thrown away. Try again.".into());
    }
    let _ = fs::remove_file(dest);
    fs::rename(&part, dest).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str, date: &str, names: &[&str], draft: bool) -> Release {
        Release {
            tag_name: tag.into(),
            name: None,
            body: None,
            published_at: Some(date.into()),
            draft,
            prerelease: false,
            assets: names
                .iter()
                .map(|n| Asset { name: n.to_string(), size: 1, digest: None, browser_download_url: String::new() })
                .collect(),
        }
    }
    #[test]
    fn picks_newest_published_game_and_highest_launcher() {
        let list = vec![
            release("0.05", "2026-12-23", &["Leviathan-Protocol-0.05-Windows-x64.zip", "Leviathan-Launcher-1.9.0.exe"], false),
            release("0.1", "2026-12-30", &["Leviathan-Protocol-0.1-Windows-x64.zip"], false),
            release("0.2", "2027-01-05", &["Leviathan-Protocol-0.2-Windows-x64.zip"], true),
            release("launcher-1.10.0", "2026-12-25", &["Leviathan-Launcher-1.10.0.exe"], false),
        ];
        assert_eq!(latest_game(&list).unwrap().0.tag_name, "0.1");
        assert_eq!(latest_launcher(&list).unwrap().0.to_string(), "1.10.0");
        assert_eq!(game_releases(&list).len(), 2);
    }
    #[test]
    fn each_repository_supplies_only_its_own_files() {
        let games = vec![release("0.1", "2026-12-30", &["Leviathan-Protocol-0.1-Windows-x64.zip", "Leviathan-Launcher-9.0.0.exe"], false)];
        let launchers = vec![release("1.0.1", "2027-01-02", &["Leviathan-Launcher-1.0.1.exe", "Leviathan-Protocol-9.9-Windows-x64.zip"], false)];
        let list = combine(games, launchers);
        assert_eq!(latest_game(&list).unwrap().0.tag_name, "0.1");
        assert_eq!(latest_launcher(&list).unwrap().0.to_string(), "1.0.1");
    }
}
