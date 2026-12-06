use std::{env, fs};

/// The OAuth client ids (and Google's client secret, which a desktop app can't keep secret),
/// compiled in as `FIETS_<NAME>`. Each is taken from the environment if set there, else from
/// `<NAME>` in the repo root's `.env`. A missing one leaves its service unconnectable.
const CLIENT_IDS: [&str; 5] = [
    "INTERVALS_CLIENT_ID",
    "DROPBOX_CLIENT_ID",
    "GOOGLE_CLIENT_ID",
    "GOOGLE_CLIENT_SECRET",
    "ONEDRIVE_CLIENT_ID",
];

fn client_ids() {
    println!("cargo:rerun-if-changed=../.env");
    let dotenv = fs::read_to_string("../.env").unwrap_or_default();
    for name in CLIENT_IDS {
        let variable = format!("FIETS_{name}");
        println!("cargo:rerun-if-env-changed={variable}");
        if env::var_os(&variable).is_some() {
            continue;
        }
        let value = dotenv.lines().find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == name).then(|| value.trim().trim_matches(['"', '\'']))
        });
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            println!("cargo:rustc-env={variable}={value}");
        }
    }
}

fn main() {
    client_ids();
    tauri_build::build()
}
