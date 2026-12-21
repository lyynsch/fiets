/*!
 * The built-in workouts, two or three per zone. Powers are fractions of FTP, in the middle of
 * their zone (Coggan's: recovery below 55 %, endurance 56–75 %, tempo 76–87 %, sweet spot
 * 88–94 %, threshold 95–105 %, VO2max 106–120 %, anaerobic 121–150 %, sprint above).
 */

use super::{Effort, Intervals, MainSet, Recipe, RecipeError, Rest, WarmUp, Zone};

const MINUTE: u32 = 60;

/** Every built-in workout, easiest zone first */
pub fn catalog() -> &'static [Recipe] {
    CATALOG
}

/** The built-in workout with this id */
pub fn recipe(id: &str) -> Result<&'static Recipe, RecipeError> {
    CATALOG
        .iter()
        .find(|recipe| recipe.id == id)
        .ok_or_else(|| RecipeError::UnknownRecipe(id.to_string()))
}

const EASY: Rest = Rest {
    ratio: 0.0,
    min_s: 0,
    power: 0.5,
};

static CATALOG: &[Recipe] = &[
    // Recovery
    Recipe {
        id: "recovery-spin",
        name: "Recovery spin",
        zone: Zone::Recovery,
        description: "Easy spinning to recover from hard days. Keep it light; it should feel too easy.",
        minutes: 20..=90,
        default_minutes: 30,
        warm_up: WarmUp::Gentle { to: 0.5 },
        main: MainSet::Steady { power: 0.5 },
    },
    Recipe {
        id: "recovery-spin-ups",
        name: "Recovery with spin-ups",
        zone: Zone::Recovery,
        description: "Easy riding with a minute of fast pedalling every few minutes, to keep the legs supple.",
        minutes: 20..=90,
        default_minutes: 45,
        warm_up: WarmUp::Gentle { to: 0.5 },
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.55,
                cadence: Some(105),
            },
            lengths: &[MINUTE],
            preferred_length: MINUTE,
            rest: Rest {
                ratio: 6.0,
                ..EASY
            },
            reps: 1..=12,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 1.0 / 7.0,
            max_work_s: 12 * MINUTE,
            fill_power: 0.5,
        }),
    },
    // Endurance
    Recipe {
        id: "endurance",
        name: "Endurance",
        zone: Zone::Endurance,
        description: "Steady aerobic riding: the base everything else is built on.",
        minutes: 30..=300,
        default_minutes: 60,
        warm_up: WarmUp::Gentle { to: 0.68 },
        main: MainSet::Steady { power: 0.68 },
    },
    Recipe {
        id: "endurance-cadence",
        name: "Endurance with cadence drills",
        zone: Zone::Endurance,
        description: "Endurance riding with stretches at a high cadence, for a smoother pedal stroke.",
        minutes: 30..=180,
        default_minutes: 60,
        warm_up: WarmUp::Gentle { to: 0.65 },
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.68,
                cadence: Some(105),
            },
            lengths: &[3 * MINUTE, 5 * MINUTE],
            preferred_length: 5 * MINUTE,
            rest: Rest {
                ratio: 1.0,
                min_s: 0,
                power: 0.65,
            },
            reps: 1..=12,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.3,
            max_work_s: 45 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "endurance-tempo",
        name: "Endurance with tempo",
        zone: Zone::Endurance,
        description: "Endurance riding with a few tempo stretches, for the long, steady efforts of a long ride.",
        minutes: 45..=240,
        default_minutes: 90,
        warm_up: WarmUp::Standard,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.8,
                cadence: None,
            },
            lengths: &[10 * MINUTE, 15 * MINUTE],
            preferred_length: 10 * MINUTE,
            rest: Rest {
                ratio: 1.0,
                min_s: 10 * MINUTE,
                power: 0.65,
            },
            reps: 1..=6,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.3,
            max_work_s: 60 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // Tempo
    Recipe {
        id: "tempo-blocks",
        name: "Tempo blocks",
        zone: Zone::Tempo,
        description: "Blocks at tempo with short breaks: comfortably hard, the pace of a long, hard ride.",
        minutes: 45..=180,
        default_minutes: 60,
        warm_up: WarmUp::Standard,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.83,
                cadence: None,
            },
            lengths: &[10 * MINUTE, 15 * MINUTE, 20 * MINUTE],
            preferred_length: 15 * MINUTE,
            rest: Rest {
                ratio: 0.25,
                min_s: 4 * MINUTE,
                power: 0.6,
            },
            reps: 1..=5,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.7,
            max_work_s: 90 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "steady-tempo",
        name: "Steady tempo",
        zone: Zone::Tempo,
        description: "One or two long, unbroken tempo efforts, for staying power.",
        minutes: 45..=180,
        default_minutes: 75,
        warm_up: WarmUp::Standard,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.8,
                cadence: None,
            },
            lengths: &[
                20 * MINUTE,
                25 * MINUTE,
                30 * MINUTE,
                40 * MINUTE,
                45 * MINUTE,
                50 * MINUTE,
                60 * MINUTE,
            ],
            preferred_length: 40 * MINUTE,
            rest: Rest {
                ratio: 0.2,
                min_s: 5 * MINUTE,
                power: 0.6,
            },
            reps: 1..=2,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.75,
            max_work_s: 100 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // Sweet spot
    Recipe {
        id: "sweet-spot",
        name: "Sweet spot intervals",
        zone: Zone::SweetSpot,
        description: "Intervals just under threshold: a lot of training for the fatigue they cost.",
        minutes: 45..=150,
        default_minutes: 60,
        warm_up: WarmUp::Standard,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.9,
                cadence: None,
            },
            lengths: &[8 * MINUTE, 10 * MINUTE, 12 * MINUTE, 15 * MINUTE, 20 * MINUTE],
            preferred_length: 12 * MINUTE,
            rest: Rest {
                ratio: 0.3,
                min_s: 3 * MINUTE,
                power: 0.55,
            },
            reps: 2..=6,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.65,
            max_work_s: 75 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "long-sweet-spot",
        name: "Long sweet spot",
        zone: Zone::SweetSpot,
        description: "Long sweet spot efforts, for holding a hard pace for longer.",
        minutes: 60..=180,
        default_minutes: 90,
        warm_up: WarmUp::Standard,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.88,
                cadence: None,
            },
            lengths: &[20 * MINUTE, 25 * MINUTE, 30 * MINUTE],
            preferred_length: 25 * MINUTE,
            rest: Rest {
                ratio: 0.25,
                min_s: 5 * MINUTE,
                power: 0.55,
            },
            reps: 1..=4,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.7,
            max_work_s: 100 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // Threshold
    Recipe {
        id: "threshold",
        name: "Threshold intervals",
        zone: Zone::Threshold,
        description: "Intervals at your FTP, to raise it.",
        minutes: 45..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.98,
                cadence: None,
            },
            lengths: &[8 * MINUTE, 10 * MINUTE, 12 * MINUTE, 15 * MINUTE],
            preferred_length: 10 * MINUTE,
            rest: Rest {
                ratio: 0.4,
                min_s: 4 * MINUTE,
                power: 0.5,
            },
            reps: 2..=5,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.55,
            max_work_s: 50 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "long-threshold",
        name: "Long threshold",
        zone: Zone::Threshold,
        description: "Two or three long efforts just under FTP: the classic way to build it.",
        minutes: 60..=150,
        default_minutes: 75,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 0.95,
                cadence: None,
            },
            lengths: &[15 * MINUTE, 20 * MINUTE],
            preferred_length: 20 * MINUTE,
            rest: Rest {
                ratio: 0.3,
                min_s: 5 * MINUTE,
                power: 0.5,
            },
            reps: 2..=3,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.6,
            max_work_s: 60 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "over-unders",
        name: "Over-unders",
        zone: Zone::Threshold,
        description: "Just under and just over FTP by turns, to learn to recover while still working hard.",
        minutes: 45..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::OverUnder {
                under: 0.95,
                under_s: 2 * MINUTE,
                over: 1.05,
                over_s: MINUTE,
            },
            lengths: &[9 * MINUTE, 12 * MINUTE, 15 * MINUTE],
            preferred_length: 12 * MINUTE,
            rest: Rest {
                ratio: 0.4,
                min_s: 4 * MINUTE,
                power: 0.5,
            },
            reps: 2..=4,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.5,
            max_work_s: 48 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // VO2max
    Recipe {
        id: "vo2max",
        name: "VO2max intervals",
        zone: Zone::Vo2Max,
        description: "Hard efforts of a few minutes with as much rest, for a bigger engine.",
        minutes: 40..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 1.15,
                cadence: None,
            },
            lengths: &[3 * MINUTE, 4 * MINUTE, 5 * MINUTE],
            preferred_length: 4 * MINUTE,
            rest: Rest {
                ratio: 1.0,
                ..EASY
            },
            reps: 3..=6,
            max_sets: 2,
            set_rest_s: 8 * MINUTE,
            work_share: 0.45,
            max_work_s: 28 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "long-vo2max",
        name: "Long VO2max intervals",
        zone: Zone::Vo2Max,
        description: "Longer efforts a little above threshold, to hold a high power for longer.",
        minutes: 45..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 1.08,
                cadence: None,
            },
            lengths: &[5 * MINUTE, 6 * MINUTE, 8 * MINUTE],
            preferred_length: 6 * MINUTE,
            rest: Rest {
                ratio: 0.75,
                ..EASY
            },
            reps: 3..=6,
            max_sets: 1,
            set_rest_s: 0,
            work_share: 0.5,
            max_work_s: 30 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "thirty-thirties",
        name: "30/30s",
        zone: Zone::Vo2Max,
        description: "30 seconds hard, 30 seconds easy, in sets: time near VO2max without long efforts.",
        minutes: 40..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 1.2,
                cadence: None,
            },
            lengths: &[30],
            preferred_length: 30,
            rest: Rest {
                ratio: 1.0,
                ..EASY
            },
            reps: 8..=12,
            max_sets: 3,
            set_rest_s: 5 * MINUTE,
            work_share: 0.3,
            max_work_s: 18 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // Anaerobic
    Recipe {
        id: "anaerobic",
        name: "Anaerobic capacity",
        zone: Zone::Anaerobic,
        description: "Very hard efforts of one to two minutes with long rests, for attacks and short climbs.",
        minutes: 45..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 1.3,
                cadence: None,
            },
            lengths: &[MINUTE, 90, 2 * MINUTE],
            preferred_length: 90,
            rest: Rest {
                ratio: 2.0,
                ..EASY
            },
            reps: 4..=8,
            max_sets: 2,
            set_rest_s: 8 * MINUTE,
            work_share: 0.2,
            max_work_s: 16 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "short-anaerobic",
        name: "Short anaerobic efforts",
        zone: Zone::Anaerobic,
        description: "30-second efforts well above VO2max, each with a full rest.",
        minutes: 40..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 1.5,
                cadence: None,
            },
            lengths: &[30],
            preferred_length: 30,
            rest: Rest {
                ratio: 0.0,
                min_s: 150,
                power: 0.5,
            },
            reps: 4..=8,
            max_sets: 3,
            set_rest_s: 8 * MINUTE,
            work_share: 0.12,
            max_work_s: 8 * MINUTE,
            fill_power: 0.65,
        }),
    },
    // Sprint
    Recipe {
        id: "sprints",
        name: "Sprints",
        zone: Zone::Sprint,
        description: "All-out sprints of 15 to 20 seconds with a full recovery, for top-end power.",
        minutes: 40..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 2.0,
                cadence: None,
            },
            lengths: &[15, 20],
            preferred_length: 15,
            rest: Rest {
                ratio: 0.0,
                min_s: 4 * MINUTE + 45,
                power: 0.5,
            },
            reps: 3..=6,
            max_sets: 2,
            set_rest_s: 10 * MINUTE,
            work_share: 0.05,
            max_work_s: 3 * MINUTE,
            fill_power: 0.65,
        }),
    },
    Recipe {
        id: "sprint-sets",
        name: "Sprint sets",
        zone: Zone::Sprint,
        description: "Sets of short, fast sprints with a little rest between them, for a quick jump.",
        minutes: 40..=120,
        default_minutes: 60,
        warm_up: WarmUp::WithOpeners,
        main: MainSet::Intervals(Intervals {
            effort: Effort::Steady {
                power: 2.2,
                cadence: Some(110),
            },
            lengths: &[10],
            preferred_length: 10,
            rest: Rest {
                ratio: 0.0,
                min_s: 110,
                power: 0.5,
            },
            reps: 3..=5,
            max_sets: 3,
            set_rest_s: 10 * MINUTE,
            work_share: 0.05,
            max_work_s: 150,
            fill_power: 0.65,
        }),
    },
];
