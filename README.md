# Leviathan Protocol launcher

A Windows launcher (Tauri 2: `src/` is the screen, `src-tauri/` the Rust behind it) that downloads, updates and plays the game.

## What players get
`Leviathan-Launcher-Setup-x.y.z.exe` installs it to `C:\Program Files\Leviathan Launcher` for the whole PC, which needs administrator approval. The game goes in `C:\ProgramData\LeviathanProtocol\game`, one copy per PC: the Windows account that installed it can update it, others can only play. Signing in is not needed for anything.

## Portable copy
`Leviathan-Launcher.exe` (the same bytes as the update file) runs from any folder without installing. It needs WebView2, which Windows 11 includes. Keep it in a folder it can write to, or it cannot update itself. The game still goes in ProgramData.

## Publishing
Game builds come from the GitHub Releases of `lachlanmaclean/leviathandistribution`, launcher updates from the releases of this repository. Drafts and prereleases are ignored. Publishing is Lachlan's alone.

- **A game build:** attach a zip named `Leviathan-Protocol-<build>-Windows-x64.zip` holding `Leviathan Protocol.exe`. The release tag is the build number shown to players, and the newest published release wins. The release text becomes the bulletin and patch notes (lines starting `- ` become the list).
- **A launcher update:** attach `Leviathan-Launcher-<x.y.z>.exe` to a release of this repository. The highest version wins. It must match the version in `src-tauri/Cargo.toml`.
- **New players:** attach `Leviathan-Launcher-Setup-<x.y.z>.exe` there too, and point the website's download button at it.

GitHub's checksum for each file is verified before anything is replaced.

## Building
Needs Node, Rust (MSVC) and the Visual Studio C++ tools.

    npm install
    npm run build

Change `version` in `src-tauri/Cargo.toml` for each launcher release. The installer is in `src-tauri/target/release/bundle/nsis/`, the update file is `src-tauri/target/release/leviathan-launcher.exe` (rename it as above). Copies ready to attach go in `dist/`.

## Testing
    npm test
    npx tauri build --debug --no-bundle
    node tests/e2e.mjs

The second one drives the real launcher against a pretend release and account server: install, resume, play, update, a damaged download, signing in, and a good and a broken self-update. Debug builds alone read `LEVIATHAN_LAUNCHER_DATA`, `LEVIATHAN_LAUNCHER_API` and `LEVIATHAN_AUTH_URL`.

## Self-update
In Program Files, Windows asks for approval before the files are swapped (and again if a bad update has to be undone). The running exe is renamed aside, the verified new one takes its name and is started. If its screen does not come up within 45 s, the old one is put back and that version is not tried again.

## Turning login on
Set `AUTH_URL` in `src-tauri/src/auth.rs` (the two calls it expects are described there) and release a new launcher. The corner then shows Sign In. The game receives a short-lived `LEVIATHAN_TICKET` environment variable; the game and server do not read it yet. There is no account creation.
