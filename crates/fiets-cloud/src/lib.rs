//! The rider's own cloud storage, where their devices meet to sync: Dropbox, Google Drive and
//! OneDrive (each through its app folder, which Fiets alone sees), or a folder on this computer
//! that another program keeps in step (iCloud Drive, Syncthing, a desktop sync client).
//!
//! Fiets runs no server: each device writes its own files into the storage and reads the
//! others'. This crate only moves named files; what is in them is the store's business.

pub mod dropbox;
pub mod error;
pub mod folder;
pub mod google_drive;
mod http;
pub mod local;
pub mod oauth;
pub mod onedrive;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod tokens;
