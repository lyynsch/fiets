//! The built-in workouts (`fiets_workout::recipes`): made at a length, ridden without saving,
//! saved to the library or planned, and a saved or planned one made again at another length.

use fiets_store::error::StoreError;
use fiets_store::planned_workouts::{PlannedWorkout, PlannedWorkoutId, PlannedWorkouts};
use fiets_store::workout_library::{
    LibraryEntry, LibraryWorkout, RecipeLink, WorkoutCategory, WorkoutId, WorkoutLibrary,
};
use fiets_workout::recipes::{recipe, Outline, Recipe, Zone};
use fiets_workout::workout_parser::Workout;

use crate::{
    app::error::AppResult,
    ride::workout::{Selection, WorkoutState},
};

/** A built-in workout made at one length */
#[derive(Debug, Clone)]
pub struct MadeWorkout {
    pub recipe: &'static Recipe,
    pub workout: Workout,
    pub outline: Outline,
}

impl MadeWorkout {
    fn link(&self) -> RecipeLink {
        RecipeLink {
            recipe_id: self.recipe.id.to_string(),
            minutes: self.outline.minutes,
        }
    }
}

/** The built-in workout `id` made `minutes` long, or at its default length */
pub fn make_built_in(id: &str, minutes: Option<u32>) -> AppResult<MadeWorkout> {
    let recipe = recipe(id)?;
    let minutes = minutes.unwrap_or(recipe.default_minutes);
    Ok(MadeWorkout {
        recipe,
        workout: recipe.make(minutes)?,
        outline: recipe.outline(minutes)?,
    })
}

/** The library category of a built-in workout's zone: the same eight */
pub fn category_of(zone: Zone) -> WorkoutCategory {
    match zone {
        Zone::Recovery => WorkoutCategory::Recovery,
        Zone::Endurance => WorkoutCategory::Endurance,
        Zone::Tempo => WorkoutCategory::Tempo,
        Zone::SweetSpot => WorkoutCategory::SweetSpot,
        Zone::Threshold => WorkoutCategory::Threshold,
        Zone::Vo2Max => WorkoutCategory::Vo2Max,
        Zone::Anaerobic => WorkoutCategory::Anaerobic,
        Zone::Sprint => WorkoutCategory::Sprint,
    }
}

/**
 * Makes the built-in workout `minutes` long the one the next start runs, without adding it to
 * the library: it is kept outside it, so the ride has its workout and name. Rejected while a
 * workout is running.
 */
pub async fn select_built_in(
    id: &str,
    minutes: u32,
    library: &WorkoutLibrary,
    workout_state: &WorkoutState,
) -> AppResult<Selection> {
    let made = make_built_in(id, Some(minutes))?;
    let workout_id = library
        .add_unlisted_from_recipe(
            &made.workout,
            Some(category_of(made.recipe.zone)),
            &made.link(),
        )
        .await?;
    let selection = Selection {
        library_id: Some(workout_id.0),
        planned_id: None,
        workout: made.workout,
    };
    workout_state.select(selection.clone()).await?;
    Ok(selection)
}

/** Adds the built-in workout `minutes` long to the library, its length still changeable */
pub async fn save_built_in(
    id: &str,
    minutes: u32,
    library: &WorkoutLibrary,
) -> AppResult<LibraryEntry> {
    let made = make_built_in(id, Some(minutes))?;
    Ok(library
        .add_from_recipe(
            &made.workout,
            Some(category_of(made.recipe.zone)),
            &made.link(),
        )
        .await?)
}

/** Plans the built-in workout `minutes` long for `planned_for` (unix ms), as the plan's own */
pub async fn plan_built_in(
    id: &str,
    minutes: u32,
    planned_for: i64,
    note: Option<&str>,
    plans: &PlannedWorkouts,
) -> AppResult<PlannedWorkout> {
    let made = make_built_in(id, Some(minutes))?;
    Ok(plans
        .plan_from_recipe(
            &made.workout,
            Some(category_of(made.recipe.zone)),
            &made.link(),
            planned_for,
            note,
        )
        .await?)
}

/**
 * Makes a library workout from a built-in one again at `minutes`. One that isn't (any more) a
 * built-in one's is refused.
 */
pub async fn change_workout_length(
    id: WorkoutId,
    minutes: u32,
    library: &WorkoutLibrary,
) -> AppResult<LibraryWorkout> {
    let entry = library.get(id).await?.entry;
    let link = entry.recipe.ok_or(StoreError::NotFromRecipe(id.0))?;
    let made = remade(&link, minutes, &entry.name)?;
    Ok(library.remake(id, &made.workout, &made.link()).await?)
}

/**
 * Makes a plan's workout from a built-in one again at `minutes`: the plan's own changes, a
 * library one stays and the plan gets its own copy.
 */
pub async fn change_plan_length(
    id: PlannedWorkoutId,
    minutes: u32,
    plans: &PlannedWorkouts,
) -> AppResult<PlannedWorkout> {
    let plan = plans.get(id).await?;
    let workout_id = plan
        .workout_id
        .ok_or(StoreError::PlannedWorkoutDeleted(id.0))?;
    let link = plan
        .workout_recipe
        .ok_or(StoreError::NotFromRecipe(workout_id.0))?;
    let name = plan.workout_name.unwrap_or_default();
    let made = remade(&link, minutes, &name)?;
    Ok(plans
        .remake_workout(id, &made.workout, &made.link())
        .await?)
}

/** The linked built-in workout made at `minutes`, under the name the rider gave it */
fn remade(link: &RecipeLink, minutes: u32, name: &str) -> AppResult<MadeWorkout> {
    let mut made = make_built_in(&link.recipe_id, Some(minutes))?;
    if !name.trim().is_empty() {
        made.workout.name = name.to_string();
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use fiets_store::Store;

    use super::*;

    #[tokio::test]
    async fn a_saved_built_in_workout_is_made_again_at_another_length_under_its_own_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let saved = save_built_in("vo2max", 60, &store.library).await.unwrap();
        assert_eq!(saved.labels.category, Some(WorkoutCategory::Vo2Max));
        assert_eq!(saved.duration_ms, 60 * 60_000);
        store.library.rename(saved.id, "Tuesday VO2").await.unwrap();

        let longer = change_workout_length(saved.id, 90, &store.library)
            .await
            .unwrap();

        assert_eq!(longer.entry.duration_ms, 90 * 60_000);
        assert_eq!(longer.entry.name, "Tuesday VO2");
        assert_eq!(
            longer.blocks,
            recipe("vo2max").unwrap().make(90).unwrap().blocks
        );
    }

    #[tokio::test]
    async fn a_planned_built_in_workout_changes_length_and_a_length_out_of_range_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), Arc::new(|_| {}));
        let plan = plan_built_in("sweet-spot", 60, 0, None, &store.plans)
            .await
            .unwrap();

        let longer = change_plan_length(plan.id, 90, &store.plans).await.unwrap();
        assert_eq!(longer.workout_recipe.map(|link| link.minutes), Some(90));

        let error = change_plan_length(plan.id, 500, &store.plans)
            .await
            .unwrap_err();
        assert_eq!(error.kind(), "builtInWorkout");
    }

    #[test]
    fn an_unknown_built_in_workout_is_refused() {
        let error = make_built_in("nope", None).unwrap_err();
        assert_eq!(error.kind(), "builtInWorkout");
    }
}
