//! Every type the frontend sends or receives, and how it is made from the domain types (or
//! back, for a command's arguments). Renaming a domain type or variant doesn't change the IPC
//! contract; changing one here does, and needs the same change in the frontend's models. Only
//! `app/` and `commands/` use it.

#[cfg(any(target_os = "android", test))]
pub mod android;
pub mod built_in;
pub mod device;
pub mod export;
pub mod history;
pub mod intervals;
pub mod library;
pub mod plan;
pub mod profile;
pub mod recording;
pub mod ride;
pub mod sync;
pub mod workout;
