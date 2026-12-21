/*!
 * Fiets's built-in workouts: recipes, not fixed blocks. A recipe makes a workout of any length
 * in its range, without guessing: the warm-up and cool-down grow with the ride within limits,
 * and the main set takes the time left by the rules of its zone (how long an effort may be,
 * its rest, how much time in the zone is sensible). Past what the zone allows, the rest of the
 * ride is endurance riding around the set, never more hard work.
 */

mod catalog;

use std::ops::RangeInclusive;

use thiserror::Error;

use crate::workout_parser::{Block, Workout};

pub use catalog::{catalog, recipe};

/** minutes, the step between the durations a rider is offered */
pub const DURATION_STEP_MINUTES: u32 = 15;

const SECONDS_PER_MINUTE: u32 = 60;
/** seconds, what a rest is rounded to */
const REST_ROUNDING_S: u32 = 15;
/** seconds, left over endurance riding below this goes into the cool-down instead */
const MIN_FILL_S: u32 = 60;
/** seconds, left over endurance riding from this on goes half before the main set */
const SPLIT_FILL_S: u32 = 10 * SECONDS_PER_MINUTE;
/** what a candidate's cost adds for each set past the first, as a share of the work aimed for */
const EXTRA_SET_COST: f64 = 0.15;

/** The zone a recipe trains, easiest first, as the library's categories */
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Recovery,
    Endurance,
    Tempo,
    SweetSpot,
    Threshold,
    Vo2Max,
    Anaerobic,
    Sprint,
}

/** Why a recipe made no workout */
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecipeError {
    #[error("This workout can be {min} to {max} minutes long, not {minutes}.")]
    DurationOutOfRange { minutes: u32, min: u32, max: u32 },
    #[error("Fiets has no built-in workout \"{0}\".")]
    UnknownRecipe(String),
}

/**
 * A built-in workout. `id` is stored with what is made from it, so it never changes; the rest
 * may improve from one release to the next.
 */
#[derive(Debug, Clone)]
pub struct Recipe {
    pub id: &'static str,
    pub name: &'static str,
    pub zone: Zone,
    pub description: &'static str,
    /** minutes, the lengths it can be made at */
    pub minutes: RangeInclusive<u32>,
    /** minutes, the length offered first */
    pub default_minutes: u32,
    pub(crate) warm_up: WarmUp,
    pub(crate) main: MainSet,
}

/** How the ride starts */
#[derive(Debug, Clone, Copy)]
pub(crate) enum WarmUp {
    /** A short ramp up to the ride's power: recovery and endurance */
    Gentle { to: f64 },
    /** A ramp from easy to endurance */
    Standard,
    /** The ramp, then a few short efforts so the first interval doesn't come as a shock */
    WithOpeners,
}

/** What fills the time between the warm-up and the cool-down */
#[derive(Debug, Clone)]
pub(crate) enum MainSet {
    /** All of it at one power */
    Steady {
        power: f64,
    },
    Intervals(Intervals),
}

/** Efforts with rests, in one or more sets, and endurance riding around them */
#[derive(Debug, Clone)]
pub(crate) struct Intervals {
    pub(crate) effort: Effort,
    /** seconds, the lengths an effort may have */
    pub(crate) lengths: &'static [u32],
    /** seconds, the length it is, other things equal */
    pub(crate) preferred_length: u32,
    pub(crate) rest: Rest,
    /** efforts in one set */
    pub(crate) reps: RangeInclusive<u8>,
    pub(crate) max_sets: u8,
    /** seconds between two sets, at the rest's power */
    pub(crate) set_rest_s: u32,
    /** the share of the main part the efforts aim for */
    pub(crate) work_share: f64,
    /** seconds, the most time in efforts, whatever the length of the ride */
    pub(crate) max_work_s: u32,
    /** the power of the riding around the set */
    pub(crate) fill_power: f64,
}

/** One effort */
#[derive(Debug, Clone, Copy)]
pub(crate) enum Effort {
    Steady {
        power: f64,
        cadence: Option<u16>,
    },
    /** Under and over the power by turns, starting under; a length is a whole number of turns */
    OverUnder {
        under: f64,
        under_s: u32,
        over: f64,
        over_s: u32,
    },
}

/** The rest after each effort: `ratio` times its length, at least `min_s` */
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rest {
    pub(crate) ratio: f64,
    pub(crate) min_s: u32,
    pub(crate) power: f64,
}

/**
 * What a workout of a recipe is, in words a rider reads at a glance: "2 × 5 × 4 min at 115 %,
 * 4 min easy between". `None` main set: one steady effort.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub minutes: u32,
    pub main_set: Option<MainSetOutline>,
    /** seconds in the main set's efforts; all of the main part for a steady one */
    pub work_s: u32,
}

/** The efforts of a main set: `sets` × `reps` of `effort_s`, each followed by `rest_s` */
#[derive(Debug, Clone, PartialEq)]
pub struct MainSetOutline {
    pub sets: u8,
    pub reps: u8,
    pub effort_s: u32,
    /** the effort's power, fraction of FTP; an over-under's over */
    pub power: f64,
    /** an over-under's under power, below `power` */
    pub under_power: Option<f64>,
    pub rest_s: u32,
    /** seconds between two sets; 0 for one set */
    pub set_rest_s: u32,
}

/** The main set chosen for a ride: `sets` × `reps` efforts of `length` s */
#[derive(Debug, Clone, Copy, PartialEq)]
struct Choice {
    length: u32,
    reps: u8,
    sets: u8,
}

impl Recipe {
    /** The durations offered to a rider, minutes: every step in range, the bounds too */
    pub fn offered_minutes(&self) -> Vec<u32> {
        let (min, max) = (*self.minutes.start(), *self.minutes.end());
        let mut offered = vec![min];
        let mut next = (min / DURATION_STEP_MINUTES + 1) * DURATION_STEP_MINUTES;
        while next < max {
            offered.push(next);
            next += DURATION_STEP_MINUTES;
        }
        if max > min {
            offered.push(max);
        }
        offered
    }

    /** The workout `minutes` long, to the second; the same every time for the same length */
    pub fn make(&self, minutes: u32) -> Result<Workout, RecipeError> {
        if !self.minutes.contains(&minutes) {
            return Err(RecipeError::DurationOutOfRange {
                minutes,
                min: *self.minutes.start(),
                max: *self.minutes.end(),
            });
        }
        let warm_up_s = self.warm_up_s(minutes);
        let cool_down_s = cool_down_minutes(minutes) * SECONDS_PER_MINUTE;
        let main_s = self.main_s(minutes);

        let mut blocks = self.warm_up_blocks(warm_up_s);
        let (main, fill_power) = match &self.main {
            MainSet::Steady { power } => (vec![steady(main_s, *power, None)], *power),
            MainSet::Intervals(intervals) => (intervals.blocks(main_s), intervals.fill_power),
        };
        let used_s: u32 = main.iter().map(seconds_of).sum();
        let fill_s = main_s.saturating_sub(used_s);
        let (before_s, after_s, extra_cool_down_s) = split_fill(fill_s);
        if before_s > 0 {
            blocks.push(steady(before_s, fill_power, None));
        }
        blocks.extend(main);
        if after_s > 0 {
            blocks.push(steady(after_s, fill_power, None));
        }
        blocks.push(self.cool_down(cool_down_s + extra_cool_down_s));
        Ok(Workout {
            name: self.name.to_string(),
            blocks,
        })
    }

    /** What `make(minutes)` gives, outlined */
    pub fn outline(&self, minutes: u32) -> Result<Outline, RecipeError> {
        self.make(minutes)?;
        let main_s = self.main_s(minutes);
        let (main_set, work_s) = match &self.main {
            MainSet::Steady { .. } => (None, main_s),
            MainSet::Intervals(intervals) => match intervals.choose(main_s) {
                None => (None, 0),
                Some(choice) => {
                    let (power, under_power) = match intervals.effort {
                        Effort::Steady { power, .. } => (power, None),
                        Effort::OverUnder { under, over, .. } => (over, Some(under)),
                    };
                    let outline = MainSetOutline {
                        sets: choice.sets,
                        reps: choice.reps,
                        effort_s: choice.length,
                        power,
                        under_power,
                        rest_s: intervals.rest_s(choice.length),
                        set_rest_s: if choice.sets > 1 {
                            intervals.set_rest_s
                        } else {
                            0
                        },
                    };
                    (Some(outline), choice.work_s())
                }
            },
        };
        Ok(Outline {
            minutes,
            main_set,
            work_s,
        })
    }

    /** seconds between the warm-up and the cool-down */
    fn main_s(&self, minutes: u32) -> u32 {
        minutes * SECONDS_PER_MINUTE
            - self.warm_up_s(minutes)
            - cool_down_minutes(minutes) * SECONDS_PER_MINUTE
    }

    fn warm_up_s(&self, minutes: u32) -> u32 {
        let (share, min, max) = match self.warm_up {
            WarmUp::Gentle { .. } => (0.1, 5, 10),
            WarmUp::Standard => (0.15, 8, 15),
            WarmUp::WithOpeners => (0.18, 10, 18),
        };
        share_of_minutes(minutes, share, min, max) * SECONDS_PER_MINUTE
    }

    fn warm_up_blocks(&self, seconds: u32) -> Vec<Block> {
        match self.warm_up {
            WarmUp::Gentle { to } => vec![ramp(seconds, 0.4, to)],
            WarmUp::Standard => vec![ramp(seconds, 0.45, 0.72)],
            WarmUp::WithOpeners => {
                let openers = Block::Interval {
                    repeat: 3,
                    on_power: 1.05,
                    on_duration_ms: ms(30),
                    on_cadence: None,
                    off_power: 0.55,
                    off_duration_ms: ms(30),
                    off_cadence: None,
                };
                let openers_s = 3 * 60;
                vec![ramp(seconds - openers_s, 0.45, 0.72), openers]
            }
        }
    }

    fn cool_down(&self, seconds: u32) -> Block {
        match self.warm_up {
            WarmUp::Gentle { to } => ramp(seconds, to, 0.4),
            WarmUp::Standard | WarmUp::WithOpeners => ramp(seconds, 0.65, 0.45),
        }
    }
}

impl Choice {
    fn work_s(&self) -> u32 {
        u32::from(self.sets) * u32::from(self.reps) * self.length
    }
}

impl Intervals {
    /** The set for a main part of `main_s`: the cheapest choice that fits, or none at all */
    fn blocks(&self, main_s: u32) -> Vec<Block> {
        let Some(choice) = self.choose(main_s) else {
            return Vec::new();
        };
        let rest_s = self.rest_s(choice.length);
        let mut blocks = Vec::new();
        for set in 0..choice.sets {
            if set > 0 {
                blocks.push(steady(self.set_rest_s, self.rest.power, None));
            }
            match self.effort {
                Effort::Steady { power, cadence } => blocks.push(Block::Interval {
                    repeat: choice.reps,
                    on_power: power,
                    on_duration_ms: ms(choice.length),
                    on_cadence: cadence,
                    off_power: self.rest.power,
                    off_duration_ms: ms(rest_s),
                    off_cadence: None,
                }),
                Effort::OverUnder {
                    under,
                    under_s,
                    over,
                    over_s,
                } => {
                    let turns = choice.length / (under_s + over_s);
                    for _ in 0..choice.reps {
                        blocks.push(Block::Repeat {
                            repeat: u8::try_from(turns).unwrap_or(u8::MAX),
                            blocks: vec![steady(under_s, under, None), steady(over_s, over, None)],
                        });
                        blocks.push(steady(rest_s, self.rest.power, None));
                    }
                }
            }
        }
        blocks
    }

    /**
     * Of every length, reps and sets that fit in `main_s` and stay under the most work, the one
     * whose work is nearest the aim, then with the fewest sets and the length nearest the
     * preferred one. Ties go to the first found, so the choice is always the same.
     */
    fn choose(&self, main_s: u32) -> Option<Choice> {
        let aim = (f64::from(main_s) * self.work_share).min(f64::from(self.max_work_s));
        let mut best: Option<(f64, Choice)> = None;
        for &length in self.lengths {
            let rep_s = length + self.rest_s(length);
            for sets in 1..=self.max_sets {
                for reps in self.reps.clone() {
                    let efforts = u32::from(sets) * u32::from(reps);
                    let used = efforts * rep_s + u32::from(sets - 1) * self.set_rest_s;
                    let work = efforts * length;
                    if used > main_s || work > self.max_work_s {
                        continue;
                    }
                    let cost = (f64::from(work) - aim).abs()
                        + EXTRA_SET_COST * aim * f64::from(sets - 1)
                        + f64::from(length.abs_diff(self.preferred_length)) / 2.0;
                    if best.is_none_or(|(lowest, _)| cost < lowest) {
                        best = Some((cost, Choice { length, reps, sets }));
                    }
                }
            }
        }
        best.map(|(_, choice)| choice)
    }

    fn rest_s(&self, length: u32) -> u32 {
        let by_ratio = (f64::from(length) * self.rest.ratio / f64::from(REST_ROUNDING_S)).round();
        // A ratio from the catalog times a length of seconds: far inside u32.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let by_ratio = by_ratio as u32 * REST_ROUNDING_S;
        by_ratio.max(self.rest.min_s)
    }
}

/** minutes, `share` of the ride, whole, from `min` to `max` */
fn share_of_minutes(minutes: u32, share: f64, min: u32, max: u32) -> u32 {
    // Minutes of a ride times a share below 1: far inside u32.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let minutes = (f64::from(minutes) * share).round() as u32;
    minutes.clamp(min, max)
}

fn cool_down_minutes(minutes: u32) -> u32 {
    share_of_minutes(minutes, 0.1, 5, 10)
}

/**
 * Endurance riding left over: (before the main set, after it, into the cool-down). A little is
 * added to the cool-down, a lot is split, half before rounded to the minute.
 */
fn split_fill(fill_s: u32) -> (u32, u32, u32) {
    if fill_s < MIN_FILL_S {
        (0, 0, fill_s)
    } else if fill_s < SPLIT_FILL_S {
        (0, fill_s, 0)
    } else {
        let before = fill_s / 2 / SECONDS_PER_MINUTE * SECONDS_PER_MINUTE;
        (before, fill_s - before, 0)
    }
}

fn seconds_of(block: &Block) -> u32 {
    u32::try_from(block.duration_ms() / 1_000).unwrap_or(u32::MAX)
}

fn ms(seconds: u32) -> u64 {
    u64::from(seconds) * 1_000
}

fn steady(seconds: u32, power: f64, cadence: Option<u16>) -> Block {
    Block::SteadyState {
        duration_ms: ms(seconds),
        power,
        cadence,
    }
}

fn ramp(seconds: u32, power_low: f64, power_high: f64) -> Block {
    Block::Ramp {
        duration_ms: ms(seconds),
        power_low,
        power_high,
        cadence: None,
    }
}

#[cfg(test)]
mod tests;
