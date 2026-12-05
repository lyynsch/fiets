//! intervals.icu for Fliets: signing in with OAuth (`oauth`), the calendar's planned workouts
//! and uploading rides (`api`, over HTTPS in `client`), and the rules that keep Fliets's plans
//! and the calendar in step (`sync`). Knows nothing of the app, its database or its workouts:
//! workouts go back and forth as .zwo text, rides as FIT files.

pub mod api;
pub mod client;
pub mod error;
pub mod oauth;
pub mod sync;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
