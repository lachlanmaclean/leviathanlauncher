#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod auth;
mod game;
mod paths;
mod releases;
mod selfupdate;

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};

const HEALTH: &str = "https://mech.prettygoodtechsupport.com/healthz";

#[derive(Default)]
struct Shared {
    releases: Mutex<Vec<releases::Release>>,
    busy: AtomicBool,
    playing: std::sync::Arc<AtomicBool>,
}

#[derive(Serialize)]
struct Note {
    build: String,
    title: String,
    date: String,
    body: String,
}

#[derive(Serialize)]
struct Status {
    launcher: String,
    launcher_update: Option<String>,
    installed: Option<String>,
    latest: Option<String>,
    graphics: String,
    folder: String,
    notes: Vec<Note>,
    error: Option<String>,
    playing: bool,
}

#[derive(Serialize)]
struct Account {
    available: bool,
    name: Option<String>,
}

#[derive(Serialize, Clone)]
struct Progress {
    stage: String,
    done: u64,
    total: u64,
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())
}

fn reporter(app: AppHandle) -> impl Fn(&str, u64, u64) {
    let last = Mutex::new(std::time::Instant::now() - Duration::from_secs(1));
    move |stage, done, total| {
        let mut last = last.lock().unwrap();
        if done < total && last.elapsed() < Duration::from_millis(120) {
            return;
        }
        *last = std::time::Instant::now();
        let _ = app.emit("progress", Progress { stage: stage.into(), done, total });
    }
}

#[tauri::command]
async fn status(app: AppHandle) -> Result<Status, String> {
    let fetched = blocking(releases::fetch).await?;
    let shared = app.state::<Shared>();
    let error = fetched.as_ref().err().cloned();
    let list = fetched.unwrap_or_default();
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let launcher_update = releases::latest_launcher(&list)
        .filter(|(v, _)| *v > current && !selfupdate::skipped(v) && !selfupdate::just_updated())
        .map(|(v, _)| v.to_string());
    let notes = releases::game_releases(&list)
        .into_iter()
        .take(8)
        .map(|r| Note {
            build: r.tag_name.clone(),
            title: r.name.clone().unwrap_or_default(),
            date: r.published_at.clone().unwrap_or_default().chars().take(10).collect(),
            body: r.body.clone().unwrap_or_default(),
        })
        .collect();
    let latest = releases::latest_game(&list).map(|(r, _)| r.tag_name.clone());
    *shared.releases.lock().unwrap() = list;
    Ok(Status {
        launcher: current.to_string(),
        launcher_update,
        installed: game::installed(),
        latest,
        graphics: paths::graphics_preset(),
        folder: game::dir().display().to_string(),
        notes,
        error,
        playing: shared.playing.load(Ordering::SeqCst),
    })
}

#[tauri::command]
async fn server_online() -> Result<bool, String> {
    blocking(|| {
        releases::client()
            .ok()
            .and_then(|c| c.get(HEALTH).timeout(Duration::from_secs(8)).send().ok())
            .is_some_and(|r| r.status().is_success())
    })
    .await
}

/// Runs one update at a time.
async fn exclusive(shared: &Shared, work: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
    if shared.busy.swap(true, Ordering::SeqCst) {
        return Err("An update is already running".into());
    }
    let result = blocking(work).await.and_then(|r| r);
    shared.busy.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
async fn update_game(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    if shared.playing.load(Ordering::SeqCst) {
        return Err("Close the game, then update again".into());
    }
    let list = shared.releases.lock().unwrap().clone();
    let (tag, asset) = releases::latest_game(&list)
        .map(|(r, a)| (r.tag_name.clone(), a.clone()))
        .ok_or("No game release was found")?;
    let report = reporter(app);
    exclusive(&shared, move || game::update(&tag, &asset, &report)).await
}

#[tauri::command]
async fn update_launcher(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    let list = shared.releases.lock().unwrap().clone();
    let (version, asset) = releases::latest_launcher(&list)
        .map(|(v, a)| (v, a.clone()))
        .ok_or("No launcher release was found")?;
    let report = reporter(app.clone());
    exclusive(&shared, move || selfupdate::apply(&version, &asset, &|d, t| report("launcher", d, t))).await?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn play(app: AppHandle, shared: State<'_, Shared>) -> Result<(), String> {
    if shared.busy.load(Ordering::SeqCst) || shared.playing.swap(true, Ordering::SeqCst) {
        return Err("The game is already starting or updating".into());
    }
    let playing = shared.playing.clone();
    let child = blocking(|| game::start(auth::launch_ticket())).await.and_then(|r| r);
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            playing.store(false, Ordering::SeqCst);
            return Err(e);
        }
    };
    let window = app.get_webview_window("main");
    if let Some(w) = &window {
        let _ = w.minimize();
    }
    std::thread::spawn(move || {
        let _ = child.wait();
        playing.store(false, Ordering::SeqCst);
        if let Some(w) = window {
            let _ = w.unminimize();
        }
        let _ = app.emit("game-closed", ());
    });
    Ok(())
}

#[tauri::command]
fn open_folder() -> Result<(), String> {
    let dir = paths::root();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer").arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn ui_ready() {
    selfupdate::report_healthy();
}

#[tauri::command]
fn account() -> Account {
    Account { available: auth::available(), name: auth::user() }
}

#[tauri::command]
async fn sign_in(email: String, password: String) -> Result<String, String> {
    blocking(move || auth::sign_in(&email, &password)).await.and_then(|r| r)
}

#[tauri::command]
fn sign_out() {
    auth::sign_out();
}

fn main() {
    if let Some(code) = selfupdate::run_file_step() {
        std::process::exit(code);
    }
    selfupdate::tidy();
    tauri::Builder::default()
        .manage(Shared::default())
        .setup(|app| {
            // Test runs stay off the screen.
            if paths::debug_env("LEVIATHAN_LAUNCHER_AWAY").is_some() {
                if let Some(w) = app.get_webview_window("main") {
                    w.set_position(tauri::PhysicalPosition::new(6000, 0))?;
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            status, server_online, update_game, update_launcher, play, open_folder, ui_ready, account, sign_in, sign_out
        ])
        .run(tauri::generate_context!())
        .expect("the launcher could not start");
}
