// Stands in for the game in tests: notes that it ran and which ticket it was given.
fn main() {
    let ticket = std::env::var("LEVIATHAN_TICKET").unwrap_or_else(|_| "none".into());
    std::fs::write("ran.txt", ticket).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
}
