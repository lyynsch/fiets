use std::collections::BTreeMap;

use chrono::{Local, SecondsFormat, TimeZone as _};
use fiets_workout::record::{Recording, TimeSeries};

use crate::ipc::{
    export::{ExportedRide, ExportedRideSummary, ExportedWorkout},
    history::{PerceivedEffortDto, RideStatsDto, WorkoutEnd},
    library::WorkoutCategoryDto,
    plan::PlannedWorkoutDto,
    profile::UserProfile,
    recording::StepActionDto,
    workout::{BlockDto, IntensityDto},
};

/**
 * A CSV file (RFC 4180): commas, a header, CRLF. Times are ISO 8601 with the computer's
 * offset, durations seconds, an unknown value an empty cell. What someone wrote (a name, a note)
 * goes through `text`.
 */
pub struct Table {
    text: String,
}

impl Table {
    pub fn new(columns: &[&str]) -> Table {
        let mut table = Table {
            text: String::new(),
        };
        table.row(columns.iter().map(|column| (*column).to_owned()));
        table
    }

    pub fn into_text(self) -> String {
        self.text
    }

    fn row(&mut self, cells: impl IntoIterator<Item = String>) {
        let cells: Vec<String> = cells.into_iter().map(|cell| quoted(&cell)).collect();
        self.text.push_str(&cells.join(","));
        self.text.push_str("\r\n");
    }
}

pub fn profile_table(profile: Option<&UserProfile>) -> Table {
    let mut table = Table::new(&["name", "weight_kg", "ftp_w"]);
    if let Some(profile) = profile {
        table.row([
            text(&profile.name),
            cell(profile.weight_kg),
            cell(profile.ftp),
        ]);
    }
    table
}

pub fn workouts_table(workouts: &[ExportedWorkout]) -> Table {
    let mut table = Table::new(&[
        "id",
        "name",
        "in_library",
        "category",
        "tags",
        "duration_s",
        "file",
    ]);
    for exported in workouts {
        let workout = &exported.workout;
        table.row([
            workout.id.to_string(),
            text(&workout.name),
            exported.in_library.to_string(),
            workout.category.map(category).unwrap_or_default().into(),
            text(&workout.tags.join("; ")),
            seconds(workout.duration_ms),
            exported.file.clone(),
        ]);
    }
    table
}

/** A row per block; the blocks of repeat group 3 are 3.1, 3.2, ... */
pub fn blocks_table(workouts: &[ExportedWorkout]) -> Table {
    let mut table = new_blocks_table("workout_id");
    for exported in workouts {
        let id = exported.workout.id;
        add_blocks(&mut table, id, "", &exported.workout.blocks);
    }
    table
}

pub fn cues_table(workouts: &[ExportedWorkout]) -> Table {
    let mut table = Table::new(&[
        "workout_id",
        "block_position",
        "offset_s",
        "duration_s",
        "message",
    ]);
    for exported in workouts {
        for cue in &exported.workout.cues {
            table.row([
                exported.workout.id.to_string(),
                (cue.block + 1).to_string(),
                seconds(cue.offset_ms),
                cue.duration_ms.map(seconds).unwrap_or_default(),
                text(&cue.message),
            ]);
        }
    }
    table
}

/** The blocks of the workouts as they were ridden, in the columns of `blocks_table` */
pub fn ridden_blocks_table() -> Table {
    new_blocks_table("ride_id")
}

pub fn add_ridden_blocks(table: &mut Table, exported: &ExportedRide) {
    let id = exported.ride.summary.id;
    add_blocks(table, id, "", &exported.ridden_workout.blocks);
}

/** `id`: the column that says whose blocks they are */
fn new_blocks_table(id: &str) -> Table {
    Table::new(&[
        id,
        "position",
        "type",
        "repeat",
        "duration_s",
        "power_percent_ftp",
        "power_end_percent_ftp",
        "cadence_rpm",
        "resistance_percent",
        "off_duration_s",
        "off_power_percent_ftp",
        "off_cadence_rpm",
    ])
}

pub fn plans_table(plans: &[PlannedWorkoutDto]) -> Table {
    let mut table = Table::new(&[
        "id",
        "planned_for",
        "workout_id",
        "workout_name",
        "note",
        "created_at",
        "intervals_event_id",
        "ride_ids",
    ]);
    for plan in plans {
        let rides: Vec<String> = plan.rides.iter().map(|ride| ride.id.to_string()).collect();
        table.row([
            plan.id.to_string(),
            time(plan.planned_for),
            cell(plan.workout_id),
            text(plan.workout_name.as_deref().unwrap_or_default()),
            text(plan.note.as_deref().unwrap_or_default()),
            time(plan.created_at),
            cell(plan.intervals_event_id),
            rides.join("; "),
        ]);
    }
    table
}

pub fn rides_table() -> Table {
    Table::new(&[
        "id",
        "started_at",
        "ended_at",
        "workout_name",
        "workout_id",
        "planned_workout_id",
        "end",
        "workout_s",
        "paused_s",
        "perceived_effort",
        "ftp_w",
        "distance_m",
        "average_power_w",
        "max_power_w",
        "normalized_power_w",
        "intensity_factor",
        "training_stress_score",
        "work_kj",
        "average_heart_rate_bpm",
        "max_heart_rate_bpm",
        "average_cadence_rpm",
        "file",
    ])
}

/**
 * `recorded`: the ride with its recording, None if that isn't here. The workout's name is the
 * one it was ridden under, as the library's may have changed or be gone since.
 */
pub fn add_ride(
    table: &mut Table,
    exported: &ExportedRideSummary,
    recorded: Option<&ExportedRide>,
) {
    let ride = &exported.ride;
    let workout_name = recorded
        .map(|recorded| recorded.ridden_workout.name.as_str())
        .or(ride.workout_name.as_deref());
    let stats: Option<&RideStatsDto> = recorded.map(|recorded| &recorded.ride.stats);
    table.row([
        ride.id.to_string(),
        time(ride.started_at),
        time(ride.ended_at),
        text(workout_name.unwrap_or_default()),
        cell(ride.workout_id),
        cell(ride.planned_workout_id),
        end(ride.end).into(),
        seconds(ride.workout_ms),
        seconds(ride.paused_ms),
        ride.perceived_effort.map(effort).unwrap_or_default().into(),
        cell(recorded.map(|recorded| recorded.ride.ftp)),
        cell(stats.and_then(|stats| stats.distance_m)),
        decimal(stats.and_then(|stats| stats.average_power_w)),
        cell(stats.and_then(|stats| stats.max_power_w)),
        decimal(stats.and_then(|stats| stats.normalized_power_w)),
        decimal(stats.and_then(|stats| stats.intensity_factor)),
        decimal(stats.and_then(|stats| stats.training_stress_score)),
        decimal(stats.and_then(|stats| stats.work_kj)),
        decimal(stats.and_then(|stats| stats.average_heart_rate_bpm)),
        cell(stats.and_then(|stats| stats.max_heart_rate_bpm)),
        decimal(stats.and_then(|stats| stats.average_cadence_rpm)),
        cell(exported.file.as_ref()),
    ]);
}

pub fn ride_events_table() -> Table {
    Table::new(&["ride_id", "workout_s", "interval", "event", "value", "unit"])
}

/**
 * What happened during the ride, in time order: its pauses, intensity changes and skips, and
 * what the rider did to an interval, whose number in the workout is `interval`.
 */
pub fn add_ride_events(table: &mut Table, exported: &ExportedRide) {
    struct Event {
        workout_ms: u64,
        interval: Option<usize>,
        name: &'static str,
        value: String,
        unit: &'static str,
    }

    let ride = &exported.ride;
    let pauses = ride.pauses.iter().map(|pause| Event {
        workout_ms: pause.workout_ms,
        interval: None,
        name: "paused_for",
        value: pause
            .end_ms
            .map(|end| seconds(end.saturating_sub(pause.start_ms)))
            .unwrap_or_default(),
        unit: "s",
    });
    let intensities = ride.intensities.iter().map(|change| {
        let (value, unit) = match change.intensity {
            IntensityDto::Offset(watts) => (watts.to_string(), "W"),
            IntensityDto::Percent(percent) => (percent.to_string(), "%"),
        };
        Event {
            workout_ms: change.workout_ms,
            interval: None,
            name: "intensity",
            value,
            unit,
        }
    });
    let skips = exported.skips.iter().map(|skip| Event {
        workout_ms: skip.workout_ms,
        interval: None,
        name: "skipped_to",
        value: seconds(skip.to_ms),
        unit: "s",
    });
    let step_changes = ride.step_changes.iter().map(|change| {
        let (name, value, unit) = match change.action {
            StepActionDto::Extended { by_ms } => ("extended_by", seconds(by_ms), "s"),
            StepActionDto::Held => ("held", String::new(), ""),
            StepActionDto::LetGo => ("let_go", String::new(), ""),
            StepActionDto::Repeated { by_ms } => ("repeated_for", seconds(by_ms), "s"),
            StepActionDto::Skipped { left_ms } => ("skipped_with_left", seconds(left_ms), "s"),
            StepActionDto::PowerOffset { watts } => ("power_offset", watts.to_string(), "W"),
            StepActionDto::ResistanceOffset { percent } => {
                ("resistance_offset", percent.to_string(), "%")
            }
            StepActionDto::ErgOff { resistance } => ("erg_off_at", resistance.to_string(), "%"),
            StepActionDto::ErgOn => ("erg_on", String::new(), ""),
        };
        Event {
            workout_ms: change.workout_ms,
            interval: Some(change.step + 1),
            name,
            value,
            unit,
        }
    });

    let mut events: Vec<Event> = pauses
        .chain(intensities)
        .chain(step_changes)
        .chain(skips)
        .collect();
    events.sort_by_key(|event| event.workout_ms);
    for event in events {
        table.row([
            ride.summary.id.to_string(),
            seconds(event.workout_ms),
            cell(event.interval),
            event.name.into(),
            event.value,
            event.unit.into(),
        ]);
    }
}

/**
 * A ride's recording: a row per moment something was measured. The target is the one in force
 * then, empty while it was free; every other cell is what was sent at that moment.
 */
pub fn recording_table(recording: &Recording) -> Table {
    #[derive(Default)]
    struct Moment {
        power: String,
        target: Option<Option<u16>>,
        cadence: String,
        speed: String,
        distance: String,
        heart_rate: String,
    }
    fn fill<T>(
        moments: &mut BTreeMap<u64, Moment>,
        series: &TimeSeries<T>,
        set: impl Fn(&mut Moment, &T),
    ) {
        for (t_ms, value) in series.points() {
            set(moments.entry(t_ms).or_default(), value);
        }
    }

    let series = &recording.series;
    let mut moments = BTreeMap::new();
    fill(&mut moments, &series.power_w, |m, v| {
        m.power = v.to_string()
    });
    fill(&mut moments, &series.target_power_w, |m, v| {
        m.target = Some(*v)
    });
    fill(&mut moments, &series.cadence_rpm, |m, v| {
        m.cadence = v.to_string()
    });
    fill(&mut moments, &series.speed_kmh, |m, v| {
        m.speed = v.to_string()
    });
    fill(&mut moments, &series.distance_m, |m, v| {
        m.distance = v.to_string()
    });
    fill(&mut moments, &series.heart_rate_bpm, |m, v| {
        m.heart_rate = cell(*v)
    });

    let mut table = Table::new(&[
        "elapsed_s",
        "workout_s",
        "power_w",
        "target_power_w",
        "cadence_rpm",
        "speed_kmh",
        "distance_m",
        "heart_rate_bpm",
    ]);
    let mut target = None;
    for (t_ms, moment) in moments {
        target = moment.target.unwrap_or(target);
        table.row([
            seconds(t_ms),
            seconds(recording.workout_ms(t_ms)),
            moment.power,
            cell(target),
            moment.cadence,
            moment.speed,
            moment.distance,
            moment.heart_rate,
        ]);
    }
    table
}

fn add_blocks(table: &mut Table, id: i64, group: &str, blocks: &[BlockDto]) {
    for (index, block) in blocks.iter().enumerate() {
        let position = format!("{group}{}", index + 1);
        let mut row = BlockRow::default();
        match block {
            BlockDto::SteadyState {
                duration_ms,
                power,
                cadence,
            } => {
                row.kind = "steady";
                row.duration = seconds(*duration_ms);
                row.power = percent(*power);
                row.cadence = cell(*cadence);
            }
            BlockDto::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence,
            } => {
                row.kind = "ramp";
                row.duration = seconds(*duration_ms);
                row.power = percent(*power_low);
                row.power_end = percent(*power_high);
                row.cadence = cell(*cadence);
            }
            BlockDto::Interval {
                repeat,
                on_power,
                on_duration_ms,
                on_cadence,
                off_power,
                off_duration_ms,
                off_cadence,
            } => {
                row.kind = "intervals";
                row.repeat = repeat.to_string();
                row.duration = seconds(*on_duration_ms);
                row.power = percent(*on_power);
                row.cadence = cell(*on_cadence);
                row.off_duration = seconds(*off_duration_ms);
                row.off_power = percent(*off_power);
                row.off_cadence = cell(*off_cadence);
            }
            BlockDto::FreeRide {
                duration_ms,
                cadence,
            } => {
                row.kind = "free_ride";
                row.duration = seconds(*duration_ms);
                row.cadence = cell(*cadence);
            }
            BlockDto::Resistance {
                duration_ms,
                percent,
                cadence,
            } => {
                row.kind = "resistance";
                row.duration = seconds(*duration_ms);
                row.resistance = percent.to_string();
                row.cadence = cell(*cadence);
            }
            BlockDto::Repeat { repeat, .. } => {
                row.kind = "repeat";
                row.repeat = repeat.to_string();
            }
        }
        table.row([
            id.to_string(),
            position.clone(),
            row.kind.into(),
            row.repeat,
            row.duration,
            row.power,
            row.power_end,
            row.cadence,
            row.resistance,
            row.off_duration,
            row.off_power,
            row.off_cadence,
        ]);
        if let BlockDto::Repeat { blocks, .. } = block {
            add_blocks(table, id, &format!("{position}."), blocks);
        }
    }
}

/** A block's cells, empty for what its type doesn't have */
#[derive(Default)]
struct BlockRow {
    kind: &'static str,
    repeat: String,
    duration: String,
    power: String,
    power_end: String,
    cadence: String,
    resistance: String,
    off_duration: String,
    off_power: String,
    off_cadence: String,
}

/**
 * What someone wrote, perhaps the author of a downloaded workout. A spreadsheet would run it as
 * a formula if it starts like one, so an apostrophe goes before it.
 */
fn text(written: &str) -> String {
    if written.starts_with(['=', '+', '-', '@', '\t', '\r', '\n']) {
        format!("'{written}")
    } else {
        written.to_owned()
    }
}

fn quoted(cell: &str) -> String {
    if cell.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_owned()
    }
}

fn cell<T: ToString>(value: Option<T>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn decimal(value: Option<f64>) -> String {
    cell(value.map(|value| (value * 1_000.0).round() / 1_000.0))
}

fn seconds(ms: u64) -> String {
    (ms as f64 / 1_000.0).to_string()
}

/** A share of FTP in %, without the digits a float adds (0.55 is 55, not 55.00000000000001) */
fn percent(share: f64) -> String {
    ((share * 1_000_000.0).round() / 10_000.0).to_string()
}

fn time(unix_ms: i64) -> String {
    Local
        .timestamp_millis_opt(unix_ms)
        .single()
        .map(|time| time.to_rfc3339_opts(SecondsFormat::Secs, false))
        .unwrap_or_default()
}

fn category(category: WorkoutCategoryDto) -> &'static str {
    match category {
        WorkoutCategoryDto::Recovery => "recovery",
        WorkoutCategoryDto::Endurance => "endurance",
        WorkoutCategoryDto::Tempo => "tempo",
        WorkoutCategoryDto::SweetSpot => "sweet_spot",
        WorkoutCategoryDto::Threshold => "threshold",
        WorkoutCategoryDto::Vo2Max => "vo2_max",
        WorkoutCategoryDto::Anaerobic => "anaerobic",
        WorkoutCategoryDto::Sprint => "sprint",
    }
}

fn effort(effort: PerceivedEffortDto) -> &'static str {
    match effort {
        PerceivedEffortDto::Easy => "easy",
        PerceivedEffortDto::Moderate => "moderate",
        PerceivedEffortDto::Hard => "hard",
        PerceivedEffortDto::VeryHard => "very_hard",
    }
}

fn end(end: WorkoutEnd) -> &'static str {
    match end {
        WorkoutEnd::Finished => "finished",
        WorkoutEnd::Stopped => "stopped",
        WorkoutEnd::Recovered => "recovered",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_quoted_only_when_it_has_to_be() {
        let mut table = Table::new(&["name"]);
        for name in ["Plain", "2×10, \"hard\"", "two\nlines"] {
            table.row([name.to_owned()]);
        }

        assert_eq!(
            table.into_text(),
            "name\r\nPlain\r\n\"2×10, \"\"hard\"\"\"\r\n\"two\nlines\"\r\n"
        );
    }

    #[test]
    fn text_never_starts_a_formula() {
        for formula in [
            "=1+1",
            "+1",
            "-5 W steps",
            "@SUM(A1)",
            "\t=1",
            "\r=1",
            "\n=1",
        ] {
            assert_eq!(text(formula), format!("'{formula}"));
        }
        for harmless in ["", "Sweet spot", "2×10 = hard", "'quoted'"] {
            assert_eq!(text(harmless), harmless);
        }
    }

    #[test]
    fn numbers_have_no_float_noise() {
        assert_eq!(percent(0.55), "55");
        assert_eq!(percent(0.8875), "88.75");
        assert_eq!(seconds(90_000), "90");
        assert_eq!(seconds(1_250), "1.25");
        assert_eq!(decimal(Some(2.0 / 3.0)), "0.667");
    }
}
