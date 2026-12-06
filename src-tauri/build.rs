use std::{env, fs};

/// The intervals.icu OAuth client id, compiled in as `FIETS_INTERVALS_CLIENT_ID`. Taken from the
/// environment if set there, else from `INTERVALS_CLIENT_ID` in the repo root's `.env`.
fn intervals_client_id() {
    println!("cargo:rerun-if-env-changed=FIETS_INTERVALS_CLIENT_ID");
    println!("cargo:rerun-if-changed=../.env");
    if env::var_os("FIETS_INTERVALS_CLIENT_ID").is_some() {
        return;
    }
    let Ok(dotenv) = fs::read_to_string("../.env") else {
        return;
    };
    let id = dotenv.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim() == "INTERVALS_CLIENT_ID").then(|| value.trim().trim_matches(['"', '\'']))
    });
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        println!("cargo:rustc-env=FIETS_INTERVALS_CLIENT_ID={id}");
    }
}

fn main() {
    intervals_client_id();
    tauri_build::build()
}
