use std::path::PathBuf;

pub const GAME_EXE: &str = "Leviathan Protocol.exe";

/// Test settings. Release builds ignore them, so players cannot be pointed elsewhere.
pub fn debug_env(name: &str) -> Option<String> {
    if cfg!(debug_assertions) {
        std::env::var(name).ok().filter(|v| !v.is_empty())
    } else {
        None
    }
}

/// Where the game and its downloads live: one copy for the whole PC. The Windows account that
/// installed it is the one that can update it; others can play it.
pub fn root() -> PathBuf {
    if let Some(dir) = debug_env("LEVIATHAN_LAUNCHER_DATA") {
        return dir.into();
    }
    let shared = std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| "C:\\ProgramData".into());
    shared.join("LeviathanProtocol")
}

/// Each player's own launcher notes.
pub fn data() -> PathBuf {
    if let Some(dir) = debug_env("LEVIATHAN_LAUNCHER_DATA") {
        return dir.into();
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    local.join("LeviathanProtocol")
}

/// The game's own saved graphics preset, for the status panel.
pub fn graphics_preset() -> String {
    let Some(roaming) = std::env::var_os("APPDATA") else { return "AUTO".into() };
    let file = PathBuf::from(roaming).join("Godot/app_userdata/Leviathan Protocol/graphics.cfg");
    match std::fs::read_to_string(file) {
        Ok(text) => preset_name(&text),
        Err(_) => "AUTO".into(),
    }
}

/// Matches the presets in the game's scripts/graphics.gd.
fn preset_name(text: &str) -> String {
    let get = |key: &str| {
        text.lines()
            .filter_map(|l| l.split_once('='))
            .find(|(k, _)| k.trim() == key)
            .map(|(_, v)| v.trim().to_string())
    };
    let scale: f32 = get("scale").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let shadows = get("shadows").unwrap_or_else(|| "2".into());
    let bounce = get("bounce").unwrap_or_else(|| "true".into());
    let surfaces = get("surfaces").unwrap_or_else(|| "1".into());
    let name = match (scale, shadows.as_str(), bounce.as_str(), surfaces.as_str()) {
        (s, "0", "false", "0") if s < 0.7 => "LOW",
        (s, "1", "false", "0") if (0.8..0.9).contains(&s) => "MEDIUM",
        (s, "2", "true", "1") if s > 0.99 => "HIGH",
        (s, "2", "true", "2") if s > 0.99 => "ULTRA",
        _ => "CUSTOM",
    };
    name.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn presets() {
        assert_eq!(super::preset_name("[graphics]\nscale=0.67\nshadows=0\nbounce=false\nsurfaces=0\n"), "LOW");
        assert_eq!(super::preset_name("[graphics]\nscale=1.0\nshadows=2\nbounce=true\nsurfaces=2\n"), "ULTRA");
        assert_eq!(super::preset_name("[graphics]\nscale=0.5\nshadows=2\n"), "CUSTOM");
    }
}
