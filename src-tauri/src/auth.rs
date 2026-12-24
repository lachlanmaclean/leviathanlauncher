//! Signing in. Built, but switched off until there is an account server: set AUTH_URL to turn it on.
//! Signing in is never needed to download, update or play.
//!
//! The server it expects:
//!   POST {AUTH_URL}/session {"email","password"}  ->  {"token","name"}
//!   POST {AUTH_URL}/ticket   Authorization: Bearer token  ->  {"ticket"}   (short lived, checked by the game server)
//! The password is never saved. The session token goes in Windows Credential Manager.
use crate::paths::debug_env;
use crate::releases::client;
use serde::Deserialize;
use std::time::Duration;

const AUTH_URL: Option<&str> = None;

#[derive(Deserialize)]
struct Session {
    token: String,
    name: String,
}
#[derive(Deserialize)]
struct Ticket {
    ticket: String,
}

fn url() -> Option<String> {
    let url = debug_env("LEVIATHAN_AUTH_URL").or_else(|| AUTH_URL.map(String::from))?;
    let safe = url.starts_with("https://") || (cfg!(debug_assertions) && url.starts_with("http://127.0.0.1:"));
    safe.then(|| url.trim_end_matches('/').to_string())
}

fn store() -> Result<keyring::Entry, String> {
    // Test runs keep their own entry.
    let service = if debug_env("LEVIATHAN_AUTH_URL").is_some() { "LeviathanProtocol-test" } else { "LeviathanProtocol" };
    keyring::Entry::new(service, "session").map_err(|e| e.to_string())
}

fn saved() -> Option<(String, String)> {
    let text = store().ok()?.get_password().ok()?;
    let (token, name) = text.split_once('\n')?;
    Some((token.to_string(), name.to_string()))
}

pub fn available() -> bool {
    url().is_some()
}

pub fn user() -> Option<String> {
    url()?;
    saved().map(|(_, name)| name)
}

pub fn sign_in(email: &str, password: &str) -> Result<String, String> {
    let url = url().ok_or("Login is unavailable")?;
    let response = client()?
        .post(format!("{url}/session"))
        .timeout(Duration::from_secs(15))
        .json(&serde_json::json!({ "email": email, "password": password }))
        .send()
        .map_err(|_| "The account server cannot be reached".to_string())?;
    if response.status() == reqwest::StatusCode::UNAUTHORIZED {
        return Err("Wrong email or password".into());
    }
    if !response.status().is_success() {
        return Err(format!("The account server answered {}", response.status()));
    }
    let session: Session = response.json().map_err(|_| "Unreadable answer from the account server".to_string())?;
    let name = session.name.replace('\n', " ");
    store()?.set_password(&format!("{}\n{}", session.token, name)).map_err(|e| e.to_string())?;
    Ok(name)
}

pub fn sign_out() {
    if let Ok(entry) = store() {
        let _ = entry.delete_credential();
    }
}

/// A ticket for the game, or nothing. Play goes ahead either way.
pub fn launch_ticket() -> Option<String> {
    let url = url()?;
    let (token, _) = saved()?;
    let response = client().ok()?.post(format!("{url}/ticket")).bearer_auth(token).timeout(Duration::from_secs(8)).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<Ticket>().ok().map(|t| t.ticket)
}
