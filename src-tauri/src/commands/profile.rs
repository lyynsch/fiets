use tauri::State;
use fliets_store::user_profiles::UserProfiles;

use crate::{app::error::AppResult, ipc::profile::UserProfile};

/**
 * The saved profile, null before the first save.
 */
#[tauri::command(async)]
pub async fn get_user_profile(profiles: State<'_, UserProfiles>) -> AppResult<Option<UserProfile>> {
    let profile = profiles.get().await?;
    Ok(profile.map(UserProfile::from))
}

/**
 * Saves the profile over the previous one and returns it as saved.
 */
#[tauri::command(async)]
pub async fn save_user_profile(
    profile: UserProfile,
    profiles: State<'_, UserProfiles>,
) -> AppResult<UserProfile> {
    let saved = profiles.save(&profile.into()).await?;
    Ok(saved.into())
}
