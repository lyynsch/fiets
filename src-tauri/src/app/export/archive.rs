use std::fs::File;
use std::io::{BufWriter, Write};

use chrono::{Datelike as _, Local, TimeZone as _, Timelike as _};
use fiets_store::workout_history::{CompletedWorkout, HistoryEntry};
use fiets_store::workout_library::LibraryWorkout;
use fiets_workout::fit::encode_activity;
use fiets_workout::zwo::to_zwo;
use serde_json::Value;
use zip::write::{SimpleFileOptions, StreamWriter};
use zip::{CompressionMethod, ZipWriter};

use super::{csv, xml, ExportError};
use crate::ipc::{
    export::{ExportFormatDto, ExportedRide, ExportedRideSummary, ExportedWorkout},
    history::CompletedWorkoutSummary,
    plan::PlannedWorkoutDto,
    profile::UserProfile,
};

const README: &str = include_str!("README.txt");
/** A name's characters in a file name, at most */
const MAX_NAME_CHARS: usize = 60;

/**
 * The zip being written. It is written front to back without seeking, as the file a phone's
 * picker gives may not allow it. The tables that grow with each ride are kept until `finish`.
 */
pub struct Archive {
    zip: ZipWriter<StreamWriter<BufWriter<File>>>,
    options: SimpleFileOptions,
    format: ExportFormatDto,
    rides: Vec<ExportedRideSummary>,
    rides_table: csv::Table,
    events_table: csv::Table,
    ridden_blocks_table: csv::Table,
}

impl Archive {
    pub fn new(file: File, format: ExportFormatDto) -> Archive {
        Archive {
            zip: ZipWriter::new_stream(BufWriter::new(file)),
            options: SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .last_modified_time(now()),
            format,
            rides: vec![],
            rides_table: csv::rides_table(),
            events_table: csv::ride_events_table(),
            ridden_blocks_table: csv::ridden_blocks_table(),
        }
    }

    pub fn add_readme(&mut self) -> Result<(), ExportError> {
        self.add("README.txt", README.as_bytes())
    }

    pub fn add_profile(&mut self, profile: Option<&UserProfile>) -> Result<(), ExportError> {
        match self.format {
            ExportFormatDto::Csv => self.add_table("profile", csv::profile_table(profile)),
            _ => self.add_data(
                "profile",
                "profile",
                serde_json::to_string_pretty(&profile)?,
            ),
        }
    }

    /** `workouts`: each with whether it is in the library */
    pub fn add_workouts(
        &mut self,
        workouts: Vec<(LibraryWorkout, bool)>,
    ) -> Result<(), ExportError> {
        let mut exported = Vec::with_capacity(workouts.len());
        for (workout, in_library) in workouts {
            let file = file_name(&workout.entry.name, workout.entry.id.0);
            let zwo = to_zwo(&workout.workout());
            self.add(&format!("workouts/{file}.zwo"), zwo.as_bytes())?;
            exported.push(ExportedWorkout::new(workout, in_library, file));
        }
        match self.format {
            ExportFormatDto::Csv => {
                self.add_table("workouts", csv::workouts_table(&exported))?;
                self.add_table("workout_blocks", csv::blocks_table(&exported))?;
                self.add_table("workout_cues", csv::cues_table(&exported))
            }
            _ => self.add_data(
                "workouts",
                "workouts",
                serde_json::to_string_pretty(&exported)?,
            ),
        }
    }

    pub fn add_plans(&mut self, plans: &[PlannedWorkoutDto]) -> Result<(), ExportError> {
        match self.format {
            ExportFormatDto::Csv => self.add_table("plans", csv::plans_table(plans)),
            _ => self.add_data("plans", "plans", serde_json::to_string_pretty(plans)?),
        }
    }

    /** `recorded`: the ride with its recording, None if that isn't here or can't be read */
    pub fn add_ride(
        &mut self,
        ride: HistoryEntry,
        recorded: Option<CompletedWorkout>,
    ) -> Result<(), ExportError> {
        let file = recorded.as_ref().map(|recorded| {
            let name = &recorded.record.recording.workout.name;
            let day = Local
                .timestamp_millis_opt(ride.started_at)
                .single()
                .map(|time| time.format("%Y-%m-%d ").to_string())
                .unwrap_or_default();
            file_name(&format!("{day}{name}"), ride.id.0)
        });
        let summary = ExportedRideSummary {
            ride: CompletedWorkoutSummary::from(ride),
            file: file.clone(),
        };

        let mut exported = None;
        if let (Some(recorded), Some(file)) = (recorded, file) {
            let path = format!("rides/{file}");
            self.add(&format!("{path}.fit"), &encode_activity(&recorded.record))?;
            if self.format == ExportFormatDto::Csv {
                self.add_table(&path, csv::recording_table(&recorded.record.recording))?;
            }
            let ride = ExportedRide::from(recorded);
            if self.format != ExportFormatDto::Csv {
                self.add_data(&path, "ride", serde_json::to_string(&ride)?)?;
            }
            exported = Some(ride);
        }

        if self.format == ExportFormatDto::Csv {
            csv::add_ride(&mut self.rides_table, &summary, exported.as_ref());
            if let Some(ride) = &exported {
                csv::add_ride_events(&mut self.events_table, ride);
                csv::add_ridden_blocks(&mut self.ridden_blocks_table, ride);
            }
        }
        self.rides.push(summary);
        Ok(())
    }

    /** Writes the rides' tables and the zip's end */
    pub fn finish(mut self) -> Result<File, ExportError> {
        match self.format {
            ExportFormatDto::Csv => {
                let take = |table: &mut csv::Table| std::mem::replace(table, csv::Table::new(&[]));
                let rides = take(&mut self.rides_table);
                let events = take(&mut self.events_table);
                let blocks = take(&mut self.ridden_blocks_table);
                self.add_table("rides", rides)?;
                self.add_table("ride_events", events)?;
                self.add_table("ride_workout_blocks", blocks)?;
            }
            _ => {
                let rides = serde_json::to_string_pretty(&self.rides)?;
                self.add_data("rides", "rides", rides)?;
            }
        }
        let writer = self.zip.finish()?.into_inner();
        Ok(writer.into_inner().map_err(|e| e.into_error())?)
    }

    fn add_table(&mut self, path: &str, table: csv::Table) -> Result<(), ExportError> {
        self.add(&format!("{path}.csv"), table.into_text().as_bytes())
    }

    /** `json` as it is, or as XML with the root element `root` */
    fn add_data(&mut self, path: &str, root: &str, json: String) -> Result<(), ExportError> {
        if self.format == ExportFormatDto::Xml {
            // Through the text: an f32 keeps its short form (90.3), which a Value made
            // directly would widen (90.30000305175781).
            let value: Value = serde_json::from_str(&json)?;
            self.add(&format!("{path}.xml"), xml::to_xml(root, &value).as_bytes())
        } else {
            self.add(&format!("{path}.json"), json.as_bytes())
        }
    }

    fn add(&mut self, path: &str, bytes: &[u8]) -> Result<(), ExportError> {
        self.zip.start_file(path, self.options)?;
        self.zip.write_all(bytes)?;
        Ok(())
    }
}

/**
 * A file name any system takes: the name's letters and digits, dashes for the rest, and the
 * id, so no two are the same.
 */
fn file_name(name: &str, id: i64) -> String {
    let dashed: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let words: Vec<&str> = dashed.split('-').filter(|word| !word.is_empty()).collect();
    let short: String = words.join("-").chars().take(MAX_NAME_CHARS).collect();
    match short.trim_end_matches('-') {
        "" => id.to_string(),
        name => format!("{name}-{id}"),
    }
}

/** Now in the zip's time format, its default (1980) if the clock is out of its range */
fn now() -> zip::DateTime {
    let now = Local::now();
    let part = |value: u32| u8::try_from(value).unwrap_or_default();
    u16::try_from(now.year())
        .ok()
        .and_then(|year| {
            zip::DateTime::from_date_and_time(
                year,
                part(now.month()),
                part(now.day()),
                part(now.hour()),
                part(now.minute()),
                part(now.second()),
            )
            .ok()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_is_safe_and_its_own() {
        assert_eq!(
            file_name("Sweet spot: 2×10 / hard?", 4),
            "Sweet-spot-2-10-hard-4"
        );
        assert_eq!(file_name("../../etc", 5), "etc-5");
        assert_eq!(file_name("???", 6), "6");
        assert_eq!(file_name(&"a".repeat(200), 7).len(), MAX_NAME_CHARS + 2);
    }
}
