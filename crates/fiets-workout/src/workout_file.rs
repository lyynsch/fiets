//! A workout file in any format Fiets reads, told apart by its content rather than its name:
//! FIT (Garmin, Wahoo, TrainingPeaks), `.mrc`/`.erg` (CompuTrainer course files, from
//! TrainerRoad, Golden Cheetah and many others) and Zwift's `.zwo` XML.

use std::io;

use thiserror::Error;

use crate::erg::{is_course_file, parse_erg, ErgError};
use crate::fit_workout::{decode_workout, is_fit_file, FitWorkoutError};
use crate::workout_parser::{Workout, WorkoutParser, WorkoutParserError};

#[derive(Debug, Error)]
pub enum WorkoutFileError {
    /** The caller reads the file (`import_workout`), the parsers only its bytes. */
    #[error("Could not read the workout file: {0}")]
    ReadFailed(#[from] io::Error),
    #[error("Fiets reads .zwo, .mrc, .erg and FIT workout files, and this file is none of them.")]
    UnknownFormat,
    #[error(transparent)]
    Zwo(#[from] WorkoutParserError),
    #[error(transparent)]
    Erg(#[from] ErgError),
    #[error(transparent)]
    Fit(#[from] FitWorkoutError),
}

/**
 * Reads a workout file's bytes. Without a name of its own the workout is `fallback_name` (the
 * file's). `rider_ftp` turns powers a file gives in watts into fractions of FTP; a file that
 * has none fails without it.
 */
pub fn read_workout_file(
    bytes: &[u8],
    fallback_name: &str,
    rider_ftp: Option<u16>,
) -> Result<Workout, WorkoutFileError> {
    if is_fit_file(bytes) {
        return Ok(decode_workout(bytes, fallback_name, rider_ftp)?);
    }
    // Course files come from old Windows apps too, so they may not be UTF-8: a name with an
    // odd character is better than no workout.
    let text = String::from_utf8_lossy(bytes);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if is_course_file(text) {
        return Ok(parse_erg(text, fallback_name, rider_ftp)?);
    }
    let xml = std::str::from_utf8(bytes).map_err(|_| WorkoutFileError::UnknownFormat)?;
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    if !xml.trim_start().starts_with('<') {
        return Err(WorkoutFileError::UnknownFormat);
    }
    Ok(WorkoutParser::new().parse(xml, fallback_name)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workout_parser::Block;

    #[test]
    fn each_format_is_read_by_its_parser() {
        let zwo = "<workout_file><name>Zwo</name><workout>\
                   <SteadyState Duration=\"60\" Power=\"0.5\"/></workout></workout_file>";
        let mrc = "\u{feff}[COURSE HEADER]\nDESCRIPTION = Mrc\nMINUTES PERCENT\n\
                   [END COURSE HEADER]\n[COURSE DATA]\n0 50\n1 50\n[END COURSE DATA]\n";

        for (bytes, name) in [(zwo.as_bytes(), "Zwo"), (mrc.as_bytes(), "Mrc")] {
            let workout = read_workout_file(bytes, "file", None).unwrap();

            assert_eq!(workout.name, name);
            assert_eq!(
                workout.blocks,
                vec![Block::SteadyState {
                    duration_ms: 60_000,
                    power: 0.5,
                    cadence: None
                }]
            );
        }
    }

    #[test]
    fn a_fit_file_goes_to_the_fit_decoder() {
        let mut header = vec![14, 0x10, 0, 0, 0, 0, 0, 0];
        header.extend(b".FIT");

        assert!(matches!(
            read_workout_file(&header, "file", None),
            Err(WorkoutFileError::Fit(FitWorkoutError::Damaged(_)))
        ));
    }

    #[test]
    fn a_course_file_in_latin_1_is_read() {
        let mut mrc =
            b"DESCRIPTION = Schwelle \xe4\nMINUTES PERCENT\n[COURSE DATA]\n0 90\n1 90\n".to_vec();
        mrc.push(b'\n');

        let workout = read_workout_file(&mrc, "file", None).unwrap();

        assert_eq!(workout.name, "Schwelle \u{fffd}");
    }

    #[test]
    fn anything_else_is_an_unknown_format() {
        for bytes in [&b"just some text"[..], &[0xff, 0xfe, 0x00, 0x01][..], b""] {
            assert!(
                matches!(
                    read_workout_file(bytes, "file", None),
                    Err(WorkoutFileError::UnknownFormat)
                ),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn xml_that_isnt_a_workout_is_the_zwo_parsers_error() {
        assert!(matches!(
            read_workout_file(b"<html></html>", "file", None),
            Err(WorkoutFileError::Zwo(
                WorkoutParserError::MissingWorkoutRoot
            ))
        ));
    }
}
