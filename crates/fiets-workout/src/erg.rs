//! Reads the CompuTrainer course files many training apps write: `.mrc` with powers in % of FTP
//! and `.erg` with powers in watts. Both are text: a `[COURSE HEADER]` whose last line names the
//! columns (`MINUTES PERCENT` or `MINUTES WATTS`), then `[COURSE DATA]`, a point per line, time
//! in minutes and power. Two points at the same time are a step, two points with different
//! powers a ramp between them. A `[COURSE TEXT]` section has the messages for the rider, a
//! line each: the time in seconds, the text and how long to show it in seconds, tab-separated.

use thiserror::Error;

use crate::workout_parser::{cue_at, fitting_cues, Block, Cue, Workout};

static LOGGER_TARGET: &str = "ErgParser";

#[derive(Debug, Error, PartialEq)]
pub enum ErgError {
    #[error("The workout file has no [COURSE DATA].")]
    MissingCourseData,
    #[error(
        "The workout file's header doesn't say whether its powers are in % of FTP or in watts."
    )]
    MissingUnits,
    #[error("Line {line}: Fiets can't read \"{text}\" as minutes and a power.")]
    InvalidPoint { line: usize, text: String },
    #[error("Line {line}: the time goes back.")]
    TimeGoesBack { line: usize },
    #[error("The workout's powers are in watts. Set your FTP in the profile first, so Fiets can turn them into % of FTP.")]
    NeedsFtp,
}

/** What the course data's powers are */
#[derive(Debug, Clone, Copy, PartialEq)]
enum Units {
    /** % of FTP (.mrc) */
    Percent,
    /** W (.erg); the FTP they were written for, from the header, if it says */
    Watts { file_ftp: Option<f64> },
}

/**
 * Whether `text` is a course file, which `parse_erg` reads, rather than another format.
 */
pub fn is_course_file(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim().eq_ignore_ascii_case("[COURSE DATA]"))
}

/**
 * Parses an `.mrc` or `.erg` file's text. The name comes from the header's `DESCRIPTION`, or is
 * `fallback_name`. Watts become a fraction of the FTP the header gives (`FTP = 250`), which is
 * what the file's author meant, or else of `rider_ftp`. Times are rounded to whole seconds:
 * files write minutes with two decimals, so 0.33 min is the 20 s it stands for.
 */
pub fn parse_erg(
    text: &str,
    fallback_name: &str,
    rider_ftp: Option<u16>,
) -> Result<Workout, ErgError> {
    let lines: Vec<&str> = text.lines().collect();
    let data_start = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case("[COURSE DATA]"))
        .ok_or(ErgError::MissingCourseData)?;
    let header = lines.get(..data_start).unwrap_or_default();

    let ftp = match units(header)? {
        Units::Percent => 100.0,
        Units::Watts {
            file_ftp: Some(ftp),
        } => ftp,
        Units::Watts { file_ftp: None } => f64::from(rider_ftp.ok_or(ErgError::NeedsFtp)?),
    };
    let points = points(&lines, data_start)?;
    let blocks = blocks(&points, ftp);
    let name = header_value(header, "DESCRIPTION")
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback_name)
        .to_owned();
    let cues = course_text(&lines, &blocks);

    log::debug!(target: &LOGGER_TARGET, "Found {} blocks in {} points and {} cues", blocks.len(), points.len(), cues.len());
    Ok(Workout { name, blocks, cues })
}

/**
 * The cues in `[COURSE TEXT]`, timed from the start of the workout. A line that isn't a time
 * and a text is left out: a message is worth no failed import.
 */
fn course_text(lines: &[&str], blocks: &[Block]) -> Vec<Cue> {
    let Some(start) = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case("[COURSE TEXT]"))
    else {
        return vec![];
    };
    let cues = lines
        .iter()
        .skip(start + 1)
        .map(|line| line.trim())
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| {
            let (at_ms, message, duration_ms) = text_line(line)?;
            cue_at(blocks, at_ms, message, duration_ms)
        })
        .collect();
    fitting_cues(blocks, cues)
}

/**
 * A `[COURSE TEXT]` line: seconds, the text and maybe the seconds to show it, tab-separated;
 * without tabs, the time and the rest of the line.
 */
fn text_line(line: &str) -> Option<(u64, String, Option<u64>)> {
    let seconds_ms = |text: &str| {
        let seconds: f64 = text.trim().parse().ok()?;
        // Finite and not negative; a huge one saturates.
        (seconds.is_finite() && seconds >= 0.0).then(|| (seconds * 1_000.0).round() as u64)
    };
    let (at, rest) = line.split_once(['\t', ' '])?;
    let at_ms = seconds_ms(at)?;
    let (message, duration_ms) = match rest.rsplit_once('\t') {
        Some((message, duration)) if seconds_ms(duration).is_some() => {
            (message, seconds_ms(duration).filter(|&ms| ms > 0))
        }
        _ => (rest, None),
    };
    let message = message.trim();
    (!message.is_empty()).then(|| (at_ms, message.to_owned(), duration_ms))
}

/**
 * The units the header's column line names. An `.erg` header may give the FTP its watts were
 * written for.
 */
fn units(header: &[&str]) -> Result<Units, ErgError> {
    let columns = header
        .iter()
        .map(|line| line.trim().to_ascii_uppercase())
        .find(|line| line.starts_with("MINUTES"))
        .ok_or(ErgError::MissingUnits)?;
    if columns.contains("PERCENT") {
        Ok(Units::Percent)
    } else if columns.contains("WATTS") {
        let file_ftp = header_value(header, "FTP")
            .and_then(|ftp| ftp.parse::<f64>().ok())
            .filter(|ftp| ftp.is_finite() && *ftp > 0.0);
        Ok(Units::Watts { file_ftp })
    } else {
        Err(ErgError::MissingUnits)
    }
}

/** The trimmed value of a `KEY = value` header line, the key in any case */
fn header_value<'a>(header: &[&'a str], key: &str) -> Option<&'a str> {
    header.iter().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case(key)
            .then_some(value.trim())
    })
}

/**
 * The points from the line after `[COURSE DATA]` to `[END COURSE DATA]` (or the end), each as
 * whole seconds and its power. Blank lines are skipped, a third column is ignored.
 */
fn points(lines: &[&str], data_start: usize) -> Result<Vec<(u64, f64)>, ErgError> {
    let mut points: Vec<(u64, f64)> = vec![];
    for (index, line) in lines.iter().enumerate().skip(data_start + 1) {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        if line.is_empty() {
            continue;
        }
        let number = index + 1;
        let invalid = || ErgError::InvalidPoint {
            line: number,
            text: line.to_owned(),
        };
        let mut columns = line.split_whitespace().map(str::parse::<f64>);
        let (Some(Ok(minutes)), Some(Ok(power))) = (columns.next(), columns.next()) else {
            return Err(invalid());
        };
        if !minutes.is_finite() || minutes < 0.0 || !power.is_finite() || power < 0.0 {
            return Err(invalid());
        }
        // Finite and not negative; a time too large for u64 saturates.
        let seconds = (minutes * 60.0).round() as u64;
        if points.last().is_some_and(|&(last, _)| seconds < last) {
            return Err(ErgError::TimeGoesBack { line: number });
        }
        points.push((seconds, power));
    }
    Ok(points)
}

/**
 * A block from each point to the next one at a later time: steady when both powers are the
 * same, else a ramp. Steady blocks next to each other at the same power are one block.
 */
fn blocks(points: &[(u64, f64)], ftp: f64) -> Vec<Block> {
    let mut blocks: Vec<Block> = vec![];
    for pair in points.windows(2) {
        let [(start, from), (end, to)] = pair else {
            continue;
        };
        let duration_ms = end.saturating_sub(*start).saturating_mul(1_000);
        if duration_ms == 0 {
            continue;
        }
        let (power_low, power_high) = (from / ftp, to / ftp);
        if from != to {
            blocks.push(Block::Ramp {
                duration_ms,
                power_low,
                power_high,
                cadence: None,
            });
            continue;
        }
        if let Some(Block::SteadyState {
            duration_ms: last_ms,
            power,
            ..
        }) = blocks.last_mut()
        {
            if *power == power_low {
                *last_ms = last_ms.saturating_add(duration_ms);
                continue;
            }
        }
        blocks.push(Block::SteadyState {
            duration_ms,
            power: power_low,
            cadence: None,
        });
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_mrc_file_with_steps_and_ramps() {
        let workout = parse_erg(MRC, "file", None).unwrap();

        assert_eq!(workout.name, "Sweet spot 2x10");
        assert_eq!(
            workout.blocks,
            vec![
                Block::Ramp {
                    duration_ms: 600_000,
                    power_low: 0.4,
                    power_high: 0.75,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 600_000,
                    power: 0.9,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.5,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 600_000,
                    power: 0.9,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 20_000,
                    power_low: 0.5,
                    power_high: 0.3,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn watts_are_a_fraction_of_the_files_ftp_before_the_riders() {
        let erg = "[COURSE HEADER]\nFTP = 250\nMINUTES WATTS\n[END COURSE HEADER]\n\
                   [COURSE DATA]\n0 125\n1 125\n1 300\n2 300\n[END COURSE DATA]\n";

        let workout = parse_erg(erg, "Threshold", Some(200)).unwrap();

        assert_eq!(workout.name, "Threshold", "no DESCRIPTION: the fallback");
        assert_eq!(
            workout.blocks,
            vec![
                Block::SteadyState {
                    duration_ms: 60_000,
                    power: 0.5,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 60_000,
                    power: 1.2,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn watts_without_an_ftp_in_the_file_are_a_fraction_of_the_riders() {
        let erg = "[COURSE HEADER]\nMINUTES WATTS\n[END COURSE HEADER]\n\
                   [COURSE DATA]\n0 100\n1 300\n[END COURSE DATA]\n";

        assert_eq!(
            parse_erg(erg, "w", Some(200)).unwrap().blocks,
            vec![Block::Ramp {
                duration_ms: 60_000,
                power_low: 0.5,
                power_high: 1.5,
                cadence: None
            }]
        );
        assert_eq!(parse_erg(erg, "w", None), Err(ErgError::NeedsFtp));
    }

    #[test]
    fn crlf_lines_lower_case_tags_and_a_course_text_section_are_read() {
        let mrc = "[course header]\r\nminutes  percent\r\n[end course header]\r\n\
                   [course data]\r\n0.00\t60\r\n\r\n2.50\t60\r\n[end course data]\r\n\
                   [COURSE TEXT]\r\n0\tGo!\t10\r\n[END COURSE TEXT]\r\n";

        let workout = parse_erg(mrc, "m", None).unwrap();

        assert_eq!(
            workout.blocks,
            vec![Block::SteadyState {
                duration_ms: 150_000,
                power: 0.6,
                cadence: None
            }]
        );
        assert_eq!(workout.cues, vec![cue(0, 0, "Go!", Some(10_000))]);
    }

    #[test]
    fn course_text_is_timed_from_the_start_in_the_block_it_falls_in() {
        let mrc = format!(
            "{MRC}[COURSE TEXT]\n\
             1510\tSecond one, stay seated\t15\n\
             600 Steady now\n\
             90\tNo duration\t\n\
             later\tNot a time\t5\n\
             2120\tPast the end\t5\n\
             [END COURSE TEXT]\n"
        );

        let workout = parse_erg(&mrc, "m", None).unwrap();

        assert_eq!(
            workout.cues,
            vec![
                cue(0, 90_000, "No duration", None),
                cue(1, 0, "Steady now", None),
                cue(3, 10_000, "Second one, stay seated", Some(15_000)),
            ]
        );
    }

    fn cue(block: usize, offset_ms: u64, message: &str, duration_ms: Option<u64>) -> Cue {
        Cue {
            block,
            offset_ms,
            message: message.into(),
            duration_ms,
        }
    }

    #[test]
    fn a_file_without_course_data_or_units_is_an_error() {
        assert_eq!(
            parse_erg("[COURSE HEADER]\nMINUTES PERCENT\n", "x", None),
            Err(ErgError::MissingCourseData)
        );
        assert_eq!(
            parse_erg("[COURSE HEADER]\n[COURSE DATA]\n0 50\n", "x", None),
            Err(ErgError::MissingUnits)
        );
        assert_eq!(
            parse_erg("MINUTES GRADE\n[COURSE DATA]\n0 5\n", "x", None),
            Err(ErgError::MissingUnits)
        );
    }

    #[test]
    fn a_point_that_isnt_two_numbers_is_an_error_with_its_line() {
        for point in [
            "5", "five 50", "5 fifty", "-1 50", "1 -50", "NaN 50", "1 inf",
        ] {
            let mrc = format!("MINUTES PERCENT\n[COURSE DATA]\n0 50\n{point}\n");

            assert_eq!(
                parse_erg(&mrc, "x", None),
                Err(ErgError::InvalidPoint {
                    line: 4,
                    text: point.to_owned()
                }),
                "{point}"
            );
        }
    }

    #[test]
    fn time_that_goes_back_is_an_error() {
        let mrc = "MINUTES PERCENT\n[COURSE DATA]\n0 50\n5 50\n4 60\n";

        assert_eq!(
            parse_erg(mrc, "x", None),
            Err(ErgError::TimeGoesBack { line: 5 })
        );
    }

    #[test]
    fn only_files_with_course_data_are_course_files() {
        assert!(is_course_file(MRC));
        assert!(!is_course_file("<workout_file><workout/></workout_file>"));
    }

    const MRC: &str = "[COURSE HEADER]
VERSION = 2
UNITS = ENGLISH
DESCRIPTION = Sweet spot 2x10
FILE NAME = sweet-spot.mrc
MINUTES PERCENT
[END COURSE HEADER]
[COURSE DATA]
0.00	40
10.00	75
10.00	90
15.00	90
20.00	90
20.00	50
25.00	50
25.00	90
35.00	90
35.00	50
35.33	30
[END COURSE DATA]
";
}
