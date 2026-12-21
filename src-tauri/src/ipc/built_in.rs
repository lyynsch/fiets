use fiets_store::workout_library::RecipeLink;
use fiets_workout::recipes::{self, MainSetOutline};
use serde::Serialize;

use super::library::WorkoutCategoryDto;
use super::workout::BlockDto;
use crate::app::session::{category_of, MadeWorkout};

/**
 * A built-in workout made at one length, with the lengths it can be made at.
 * `BuiltInWorkout` in src/library/builtIn.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltInWorkoutDto {
    pub built_in_id: String,
    pub name: String,
    pub category: WorkoutCategoryDto,
    pub description: String,
    /** The lengths a rider can pick, minutes, shortest first */
    pub offered_minutes: Vec<u32>,
    /** The length it is made at, minutes */
    pub minutes: u32,
    pub duration_ms: u64,
    /** Its main set, null for one steady effort */
    pub main_set: Option<MainSetDto>,
    /** In the main set's efforts (all of a steady main part) */
    pub work_ms: u64,
    pub blocks: Vec<BlockDto>,
}

/**
 * A built-in workout's main set: `sets` × `reps` efforts of `effortMs` at `power` (an
 * over-under's over, `underPower` its under), each followed by `restMs` easy.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainSetDto {
    pub sets: u8,
    pub reps: u8,
    pub effort_ms: u64,
    /** Fraction of FTP */
    pub power: f64,
    pub under_power: Option<f64>,
    pub rest_ms: u64,
    /** Between two sets, 0 for one set */
    pub set_rest_ms: u64,
}

/**
 * Which built-in workout a saved or planned one was made from, at what length, and the lengths
 * it can be made at instead. `BuiltInLink` in src/library/builtIn.models.ts.
 */
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltInLinkDto {
    pub built_in_id: String,
    pub minutes: u32,
    pub offered_minutes: Vec<u32>,
}

impl BuiltInLinkDto {
    /** None for a built-in workout this Fiets doesn't have (a newer one's): its length stays */
    pub fn of(link: Option<RecipeLink>) -> Option<BuiltInLinkDto> {
        let link = link?;
        let recipe = recipes::recipe(&link.recipe_id).ok()?;
        Some(BuiltInLinkDto {
            offered_minutes: recipe.offered_minutes(),
            built_in_id: link.recipe_id,
            minutes: link.minutes,
        })
    }
}

impl From<&MadeWorkout> for BuiltInWorkoutDto {
    fn from(made: &MadeWorkout) -> BuiltInWorkoutDto {
        let recipe = made.recipe;
        BuiltInWorkoutDto {
            built_in_id: recipe.id.to_string(),
            name: recipe.name.to_string(),
            category: category_of(recipe.zone).into(),
            description: recipe.description.to_string(),
            offered_minutes: recipe.offered_minutes(),
            minutes: made.outline.minutes,
            duration_ms: made.workout.duration_ms(),
            main_set: made.outline.main_set.as_ref().map(MainSetDto::from),
            work_ms: seconds_ms(made.outline.work_s),
            blocks: made.workout.blocks.iter().map(BlockDto::from).collect(),
        }
    }
}

impl From<&MainSetOutline> for MainSetDto {
    fn from(main_set: &MainSetOutline) -> MainSetDto {
        MainSetDto {
            sets: main_set.sets,
            reps: main_set.reps,
            effort_ms: seconds_ms(main_set.effort_s),
            power: main_set.power,
            under_power: main_set.under_power,
            rest_ms: seconds_ms(main_set.rest_s),
            set_rest_ms: seconds_ms(main_set.set_rest_s),
        }
    }
}

fn seconds_ms(seconds: u32) -> u64 {
    u64::from(seconds) * 1_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::session::make_built_in;

    #[test]
    fn a_built_in_workout_is_camel_case() {
        let made = make_built_in("vo2max", Some(60)).unwrap();

        let json = serde_json::to_value(BuiltInWorkoutDto::from(&made)).unwrap();

        assert_eq!(json["builtInId"], "vo2max");
        assert_eq!(json["name"], "VO2max intervals");
        assert_eq!(json["category"], "vo2Max");
        assert_eq!(
            json["offeredMinutes"],
            serde_json::json!([40, 45, 60, 75, 90, 105, 120])
        );
        assert_eq!(json["minutes"], 60);
        assert_eq!(json["durationMs"], 3_600_000);
        assert_eq!(json["workMs"], 1_200_000);
        assert_eq!(
            json["mainSet"],
            serde_json::json!({
                "sets": 1,
                "reps": 5,
                "effortMs": 240_000,
                "power": 1.15,
                "underPower": null,
                "restMs": 240_000,
                "setRestMs": 0
            })
        );
        assert!(json["blocks"].as_array().unwrap().len() > 2);
        assert!(json["description"].is_string());
    }

    #[test]
    fn a_steady_one_has_no_main_set() {
        let made = make_built_in("endurance", Some(60)).unwrap();

        let json = serde_json::to_value(BuiltInWorkoutDto::from(&made)).unwrap();

        assert_eq!(json["mainSet"], serde_json::Value::Null);
    }

    #[test]
    fn a_link_has_the_lengths_to_pick_and_one_this_fiets_lacks_has_none() {
        let link = BuiltInLinkDto::of(Some(RecipeLink {
            recipe_id: "vo2max".into(),
            minutes: 75,
        }));
        assert_eq!(
            serde_json::to_value(link).unwrap(),
            serde_json::json!({
                "builtInId": "vo2max",
                "minutes": 75,
                "offeredMinutes": [40, 45, 60, 75, 90, 105, 120]
            })
        );

        let unknown = BuiltInLinkDto::of(Some(RecipeLink {
            recipe_id: "from-a-newer-fiets".into(),
            minutes: 60,
        }));
        assert_eq!(unknown, None);
    }
}
