use serde::{Deserialize, Serialize};
use tauri::State;
use velo_store::user_profiles::{self, UserProfiles};

use crate::app::error::AppResult;

/**
 * The rider's profile as the frontend shows and edits it. `UserProfile` in
 * src/profile/profile.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub name: String,
    /** kg, stored to the gram */
    pub weight_kg: Option<f64>,
    /** W */
    pub ftp: Option<u16>,
}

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

impl From<user_profiles::UserProfile> for UserProfile {
    fn from(profile: user_profiles::UserProfile) -> UserProfile {
        UserProfile {
            name: profile.name,
            weight_kg: profile.weight_g.map(|grams| f64::from(grams) / 1000.0),
            ftp: profile.ftp_w,
        }
    }
}

impl From<UserProfile> for user_profiles::UserProfile {
    /**
     * Rounds the weight to the gram. `as` saturates, so a negative weight becomes 0 g, which
     * the store refuses with a message saying why.
     */
    fn from(profile: UserProfile) -> user_profiles::UserProfile {
        user_profiles::UserProfile {
            name: profile.name,
            weight_g: profile.weight_kg.map(|kg| (kg * 1000.0).round() as u32),
            ftp_w: profile.ftp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weight_is_stored_to_the_gram() {
        let stored = user_profiles::UserProfile::from(profile(Some(64.5004)));

        assert_eq!(stored.weight_g, Some(64_500));
        assert_eq!(UserProfile::from(stored), profile(Some(64.5)));
    }

    #[test]
    fn a_negative_weight_becomes_zero_which_the_store_refuses() {
        let stored = user_profiles::UserProfile::from(profile(Some(-3.0)));

        assert_eq!(stored.weight_g, Some(0));
    }

    #[test]
    fn a_missing_weight_stays_missing() {
        let stored = user_profiles::UserProfile::from(profile(None));

        assert_eq!(stored.weight_g, None);
    }

    #[test]
    fn is_camel_case_both_ways() {
        let json = serde_json::json!({ "name": "Lyn", "weightKg": 64.5, "ftp": 245 });

        let profile: UserProfile = serde_json::from_value(json.clone()).unwrap();

        assert_eq!(profile, self::profile(Some(64.5)));
        assert_eq!(serde_json::to_value(profile).unwrap(), json);
    }

    fn profile(weight_kg: Option<f64>) -> UserProfile {
        UserProfile {
            name: "Lyn".into(),
            weight_kg,
            ftp: Some(245),
        }
    }
}
