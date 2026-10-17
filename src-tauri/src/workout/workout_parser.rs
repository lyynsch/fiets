use std::{borrow::Borrow, default, fs, io, path::Path, str::FromStr};

use roxmltree::{Document, Node};
use tauri::utils::config::parse;
use thiserror::Error;

static LOGGER_TARGET: &str = "WorkoutParser";

#[derive(Debug, Error)]
pub enum WorkoutParserError {
    #[error("Could not read the workout file: {0}")]
    ReadFailed(#[from] io::Error),
    #[error("The workout file is not valid XML: {0}")]
    InvalidXml(#[from] roxmltree::Error),
    #[error("The workout file has no <workout> element.")]
    MissingWorkoutRoot,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Block {
    SteadyState { duration_ms: u64, power: f64 },
    Ramp { duration_ms: u64, power_low: f64, power_high: f64 },
    Interval { repeat: u8, on_power: f64, on_duration_ms: u64, off_power: f64, off_duration_ms: u64 },
    FreeRide { duration_ms: u64 },
}


pub struct TextEvent {
    time_offset: u32,
    message: String
}


#[derive(Debug)]
pub struct WorkoutParser {
}

/**
 * Takes a workout file path and parses the file into separate blocks
 */
impl WorkoutParser {
    pub fn new() -> WorkoutParser {
        WorkoutParser {}
    } 

    pub fn parse(&self, file_path: &Path) -> Result<Vec<Block>, WorkoutParserError>  {
        let file_content = fs::read_to_string(file_path)?;
        let doc = Document::parse(&file_content)?;

        self.get_workout_blocks(&doc)
    }

    fn get_workout_blocks(&self, document: &Document) -> Result<Vec<Block>, WorkoutParserError> {
        let Some(workout_root) = document.descendants().find(|node| node.has_tag_name("workout")) else {
            return Err(WorkoutParserError::MissingWorkoutRoot);
        };

        let mut res: Vec<Block> = vec![];
        for block in workout_root.children() {
            if !block.is_element() {
                log::debug!(target: &LOGGER_TARGET, "Skipping invalid element {:?}", block);
                continue;
            }

            let name = block.tag_name().name();

            match name {
                "SteadyState"=> {
                    let duration = self.get_attr::<u64>(&block, "Duration");
                    let power = self.get_attr::<f64>(&block, "Power");

                    if let (Some(duration), Some(power)) = (duration, power) {
                        log::debug!(target: &LOGGER_TARGET, "Add SteadyState");
                        res.push(Block::SteadyState { duration_ms: WorkoutParser::sec_to_ms(duration), power })
                    }
                }
                "Ramp" => {
                    let duration = self.get_attr::<u64>(&block, "Duration");
                    let power_low = self.get_attr::<f64>(&block, "PowerLow");
                    let power_high = self.get_attr::<f64>(&block, "PowerHigh");

                    if let (Some(duration), Some(power_low), Some(power_high)) = (duration, power_low, power_high) {
                        log::debug!(target: &LOGGER_TARGET,"Add Ramp");
                        res.push(Block::Ramp { 
                            duration_ms: WorkoutParser::sec_to_ms(duration), 
                            power_low, 
                            power_high 
                        })
                    }
                }
                "IntervalsT" => {
                    let repeat = self.get_attr::<u8>(&block, "Repeat");
                    let on_duration = self.get_attr::<u64>(&block, "OnDuration");
                    let on_power = self.get_attr::<f64>(&block, "OnPower");
                    let off_duration = self.get_attr::<u64>(&block, "OffDuration");
                    let off_power = self.get_attr::<f64>(&block, "OffPower");

                    if let (Some(repeat), Some(on_duration), Some(on_power), Some(off_duration), Some(off_power)) =
                        (repeat, on_duration, on_power, off_duration, off_power)
                    {
                        log::debug!(target: &LOGGER_TARGET, "Add IntervalsT");
                        res.push(Block::Interval { 
                            repeat, 
                            on_power, 
                            on_duration_ms: WorkoutParser::sec_to_ms(on_duration), 
                            off_power, 
                            off_duration_ms: WorkoutParser::sec_to_ms(off_duration) 
                        });
                    }
                }
                "FreeRide" => {
                    let duration = self.get_attr::<u64>(&block, "Duration");

                    if let Some(duration) = duration {
                        log::debug!(target: &LOGGER_TARGET, "Add FreeRide");
                        res.push(Block::FreeRide { duration_ms: WorkoutParser::sec_to_ms(duration) })
                    }
                }
                "textevent" => {
                    // todo
                }
                _ => {
                    log::debug!(target: &LOGGER_TARGET, "Unknown node: {}. Skipping", name);
                }
            }
        }

        log::debug!(target: &LOGGER_TARGET, "Found {} workout blocks", res.len());
        Ok(res)
    }

    fn get_attr<T>(&self, n: &Node, attr: &str) -> Option<T> where T: FromStr {
        n.attribute(attr)?.parse::<T>().ok()
    }

    fn sec_to_ms(sec: u64) -> u64 {
        // The value comes from an untrusted file, so a huge one must not overflow.
        sec.saturating_mul(1_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_sample_workout() {
        let blocks = WorkoutParser::new().parse(&sample_path()).unwrap();

        assert!(!blocks.is_empty());
    }

    #[test]
    fn missing_file_is_a_read_error() {
        let result = WorkoutParser::new().parse(Path::new("does/not/exist.xml"));

        assert!(matches!(result, Err(WorkoutParserError::ReadFailed(_))));
    }

    #[test]
    fn invalid_xml_is_an_error() {
        let result = Document::parse("<workout_file><workout>");

        assert!(matches!(
            result.map_err(WorkoutParserError::from),
            Err(WorkoutParserError::InvalidXml(_))
        ));
    }

    #[test]
    fn missing_workout_element_is_an_error() {
        let doc = Document::parse("<workout_file></workout_file>").unwrap();

        let result = WorkoutParser::new().get_workout_blocks(&doc);

        assert!(matches!(
            result,
            Err(WorkoutParserError::MissingWorkoutRoot)
        ));
    }

    fn sample_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/workouts/sample.xml")
    }
}
