use std::collections::HashSet;

use super::*;
use crate::validation::validate_blocks;

#[test]
fn every_recipe_lasts_exactly_as_long_as_asked_at_every_minute() {
    for recipe in catalog() {
        for minutes in recipe.minutes.clone() {
            let workout = recipe.make(minutes).unwrap();
            assert_eq!(
                workout.duration_ms(),
                u64::from(minutes) * 60_000,
                "{} at {minutes} min",
                recipe.id
            );
        }
    }
}

#[test]
fn every_recipe_makes_blocks_the_editor_accepts() {
    for recipe in catalog() {
        for minutes in recipe.minutes.clone() {
            let workout = recipe.make(minutes).unwrap();
            assert_eq!(
                validate_blocks(&workout.blocks),
                Ok(()),
                "{} at {minutes} min",
                recipe.id
            );
        }
    }
}

#[test]
fn every_interval_recipe_has_a_main_set_at_every_minute_within_its_limits() {
    for recipe in catalog() {
        let MainSet::Intervals(intervals) = &recipe.main else {
            continue;
        };
        for minutes in recipe.minutes.clone() {
            let main_s = main_seconds(recipe, minutes);
            let choice = intervals.choose(main_s);
            assert!(
                choice.is_some(),
                "{} at {minutes} min has no main set",
                recipe.id
            );
            let choice = choice.unwrap();
            let work = choice.work_s();
            assert!(
                work <= intervals.max_work_s,
                "{} at {minutes} min",
                recipe.id
            );
            assert!(intervals.lengths.contains(&choice.length));
            assert!(intervals.reps.contains(&choice.reps));
            assert!((1..=intervals.max_sets).contains(&choice.sets));
        }
    }
}

#[test]
fn a_longer_ride_never_has_less_work() {
    for recipe in catalog() {
        let MainSet::Intervals(intervals) = &recipe.main else {
            continue;
        };
        let work_at = |minutes| {
            let choice = intervals.choose(main_seconds(recipe, minutes)).unwrap();
            choice.work_s()
        };
        let offered = recipe.offered_minutes();
        for pair in offered.windows(2) {
            assert!(
                work_at(pair[1]) >= work_at(pair[0]),
                "{}: {} min has less work than {} min",
                recipe.id,
                pair[1],
                pair[0]
            );
        }
    }
}

#[test]
fn over_unders_are_whole_turns() {
    for recipe in catalog() {
        if let MainSet::Intervals(Intervals {
            effort: Effort::OverUnder {
                under_s, over_s, ..
            },
            lengths,
            ..
        }) = &recipe.main
        {
            for length in *lengths {
                assert_eq!(length % (under_s + over_s), 0, "{}", recipe.id);
            }
        }
    }
}

#[test]
fn the_same_length_makes_the_same_workout() {
    for recipe in catalog() {
        let minutes = recipe.default_minutes;
        assert_eq!(recipe.make(minutes), recipe.make(minutes));
    }
}

#[test]
fn ids_are_unique_and_defaults_are_offered() {
    let mut ids = HashSet::new();
    for recipe in catalog() {
        assert!(ids.insert(recipe.id), "{} twice", recipe.id);
        assert!(recipe.minutes.contains(&recipe.default_minutes));
        assert!(recipe.offered_minutes().contains(&recipe.default_minutes));
    }
}

#[test]
fn every_zone_has_a_recipe() {
    use Zone::*;
    for zone in [
        Recovery, Endurance, Tempo, SweetSpot, Threshold, Vo2Max, Anaerobic, Sprint,
    ] {
        assert!(
            catalog().iter().any(|recipe| recipe.zone == zone),
            "{zone:?}"
        );
    }
}

#[test]
fn offered_minutes_are_the_bounds_and_the_steps_between() {
    let recipe = recipe("vo2max").unwrap();
    assert_eq!(recipe.offered_minutes(), vec![40, 45, 60, 75, 90, 105, 120]);
}

#[test]
fn a_length_out_of_range_is_refused() {
    let recipe = recipe("vo2max").unwrap();
    assert_eq!(
        recipe.make(39),
        Err(RecipeError::DurationOutOfRange {
            minutes: 39,
            min: 40,
            max: 120
        })
    );
    assert_eq!(
        super::recipe("nope").unwrap_err(),
        RecipeError::UnknownRecipe("nope".to_string())
    );
}

#[test]
fn a_long_vo2max_ride_is_endurance_around_the_capped_set() {
    let recipe = recipe("vo2max").unwrap();
    let MainSet::Intervals(intervals) = &recipe.main else {
        unreachable!()
    };
    let choice = intervals.choose(main_seconds(recipe, 120)).unwrap();
    let work = choice.work_s();
    assert!(work <= 28 * 60);

    let blocks = recipe.make(120).unwrap().blocks;
    let fill: Vec<_> = blocks
        .iter()
        .filter(|block| matches!(block, Block::SteadyState { power, .. } if *power == 0.65))
        .collect();
    assert_eq!(fill.len(), 2, "endurance before and after the set");
}

#[test]
fn an_outline_says_what_the_workout_is() {
    let outline = recipe("vo2max").unwrap().outline(60).unwrap();
    let main_set = outline.main_set.unwrap();
    assert_eq!(
        (main_set.sets, main_set.reps, main_set.effort_s),
        (1, 5, 240)
    );
    assert_eq!(main_set.power, 1.15);
    assert_eq!(main_set.rest_s, 240);
    assert_eq!(outline.work_s, 20 * 60);

    let steady = recipe("endurance").unwrap().outline(60).unwrap();
    assert_eq!(steady.main_set, None);
    assert_eq!(steady.work_s, 48 * 60);
}

#[test]
fn an_outline_has_the_blocks_work() {
    for recipe in catalog() {
        let Effort::Steady { power, .. } = (match &recipe.main {
            MainSet::Intervals(intervals) => intervals.effort,
            MainSet::Steady { .. } => continue,
        }) else {
            continue;
        };
        for minutes in recipe.offered_minutes() {
            let outline = recipe.outline(minutes).unwrap();
            let in_blocks: u64 = recipe
                .make(minutes)
                .unwrap()
                .blocks
                .iter()
                .map(|block| match block {
                    Block::Interval {
                        repeat,
                        on_power,
                        on_duration_ms,
                        ..
                    } if *on_power == power => u64::from(*repeat) * on_duration_ms,
                    _ => 0,
                })
                .sum();
            assert_eq!(
                in_blocks,
                u64::from(outline.work_s) * 1_000,
                "{} at {minutes}",
                recipe.id
            );
        }
    }
}

fn main_seconds(recipe: &Recipe, minutes: u32) -> u32 {
    recipe.main_s(minutes)
}
