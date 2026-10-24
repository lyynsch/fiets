use std::{fs, io, path::Path, str::FromStr};

use roxmltree::{Document, Node};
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

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Block {
    SteadyState { duration_ms: u64, power: f64 },
    Ramp { duration_ms: u64, power_low: f64, power_high: f64 },
    Interval { repeat: u8, on_power: f64, on_duration_ms: u64, off_power: f64, off_duration_ms: u64 },
    FreeRide { duration_ms: u64 },
}

#[derive(Debug, Default)]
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
                // Zwift's Warmup and Cooldown are ramps too, from PowerLow to PowerHigh in either
                // direction.
                "Ramp" | "Warmup" | "Cooldown" => {
                    let duration = self.get_attr::<u64>(&block, "Duration");
                    let power_low = self.get_attr::<f64>(&block, "PowerLow");
                    let power_high = self.get_attr::<f64>(&block, "PowerHigh");

                    if let (Some(duration), Some(power_low), Some(power_high)) = (duration, power_low, power_high) {
                        log::debug!(target: &LOGGER_TARGET, "Add {name} as Ramp");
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

        assert_eq!(
            blocks,
            vec![
                Block::SteadyState { duration_ms: 300_000, power: 0.605 },
                Block::Ramp { duration_ms: 300_000, power_low: 0.25, power_high: 0.75 },
                Block::Ramp { duration_ms: 300_000, power_low: 0.75, power_high: 0.25 },
                Block::Interval {
                    repeat: 3,
                    on_power: 1.0,
                    on_duration_ms: 30_000,
                    off_power: 0.5,
                    off_duration_ms: 120_000,
                },
                Block::FreeRide { duration_ms: 600_000 },
                Block::SteadyState { duration_ms: 300_000, power: 1.194 },
                Block::SteadyState { duration_ms: 300_000, power: 0.901 },
                Block::SteadyState { duration_ms: 300_000, power: 0.763 },
                Block::SteadyState { duration_ms: 300_000, power: 0.605 },
            ]
        );
    }

    #[test]
    fn steady_state_has_duration_and_power() {
        assert_eq!(
            parse(r#"<SteadyState Duration="60" Power="0.8"/>"#),
            vec![Block::SteadyState { duration_ms: 60_000, power: 0.8 }]
        );
    }

    #[test]
    fn ramp_has_duration_and_both_powers() {
        assert_eq!(
            parse(r#"<Ramp Duration="120" PowerLow="0.5" PowerHigh="0.9"/>"#),
            vec![Block::Ramp { duration_ms: 120_000, power_low: 0.5, power_high: 0.9 }]
        );
    }

    #[test]
    fn warmup_and_cooldown_are_ramps_in_both_directions() {
        let blocks = parse(
            r#"<Warmup Duration="600" PowerLow="0.25" PowerHigh="0.75"/>
               <Warmup Duration="60" PowerLow="0.75" PowerHigh="0.5"/>
               <Cooldown Duration="300" PowerLow="0.75" PowerHigh="0.25"/>
               <Cooldown Duration="30" PowerLow="0.4" PowerHigh="0.6"/>"#,
        );

        assert_eq!(
            blocks,
            vec![
                Block::Ramp { duration_ms: 600_000, power_low: 0.25, power_high: 0.75 },
                Block::Ramp { duration_ms: 60_000, power_low: 0.75, power_high: 0.5 },
                Block::Ramp { duration_ms: 300_000, power_low: 0.75, power_high: 0.25 },
                Block::Ramp { duration_ms: 30_000, power_low: 0.4, power_high: 0.6 },
            ]
        );
    }

    #[test]
    fn intervals_have_all_fields() {
        assert_eq!(
            parse(r#"<IntervalsT Repeat="5" OnDuration="40" OffDuration="20" OnPower="1.2" OffPower="0.4"/>"#),
            vec![Block::Interval {
                repeat: 5,
                on_power: 1.2,
                on_duration_ms: 40_000,
                off_power: 0.4,
                off_duration_ms: 20_000,
            }]
        );
    }

    #[test]
    fn free_ride_has_duration() {
        assert_eq!(
            parse(r#"<FreeRide Duration="600" FlatRoad="0"/>"#),
            vec![Block::FreeRide { duration_ms: 600_000 }]
        );
    }

    #[test]
    fn a_block_with_a_missing_or_invalid_attribute_is_skipped() {
        for block in [
            r#"<SteadyState Power="0.8"/>"#,
            r#"<SteadyState Duration="60"/>"#,
            r#"<SteadyState Duration="-60" Power="0.8"/>"#,
            r#"<SteadyState Duration="1.5" Power="0.8"/>"#,
            r#"<SteadyState Duration="60" Power="high"/>"#,
            r#"<Ramp Duration="60" PowerLow="0.5"/>"#,
            r#"<Warmup Duration="60" PowerHigh="0.5"/>"#,
            r#"<Cooldown PowerLow="0.5" PowerHigh="0.3"/>"#,
            r#"<IntervalsT Repeat="3" OnDuration="30" OffDuration="30" OnPower="1"/>"#,
            r#"<IntervalsT OnDuration="30" OffDuration="30" OnPower="1" OffPower="0.5"/>"#,
            r#"<FreeRide Duration=""/>"#,
        ] {
            let blocks = parse(&format!(r#"{block}<FreeRide Duration="1"/>"#));

            assert_eq!(blocks, vec![Block::FreeRide { duration_ms: 1_000 }], "{block}");
        }
    }

    #[test]
    fn a_repeat_that_does_not_fit_u8_is_skipped() {
        let blocks = parse(
            r#"<IntervalsT Repeat="300" OnDuration="30" OffDuration="30" OnPower="1" OffPower="0.5"/>"#,
        );

        assert_eq!(blocks, vec![]);
    }

    #[test]
    fn negative_and_nan_powers_parse() {
        let blocks = parse(
            r#"<SteadyState Duration="60" Power="-1"/>
               <SteadyState Duration="60" Power="NaN"/>"#,
        );

        assert_eq!(blocks[0], Block::SteadyState { duration_ms: 60_000, power: -1.0 });
        assert!(matches!(blocks[1], Block::SteadyState { power, .. } if power.is_nan()));
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn a_huge_duration_saturates() {
        let blocks = parse(&format!(
            r#"<FreeRide Duration="{}"/><FreeRide Duration="{}"/>"#,
            u64::MAX,
            u64::MAX / 10
        ));

        assert_eq!(
            blocks,
            vec![
                Block::FreeRide { duration_ms: u64::MAX },
                Block::FreeRide { duration_ms: u64::MAX },
            ]
        );
    }

    #[test]
    fn text_events_and_unknown_elements_are_ignored() {
        let blocks = parse(
            r#"<textevent timeoffset="0" message="Go"/>
               <MaxEffort Duration="20"/>
               <SteadyState Duration="60" Power="0.8"/>"#,
        );

        assert_eq!(blocks, vec![Block::SteadyState { duration_ms: 60_000, power: 0.8 }]);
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

    /**
     * Parses `blocks` as the content of a workout's <workout> element.
     */
    fn parse(blocks: &str) -> Vec<Block> {
        let xml = format!("<workout_file><workout>{blocks}</workout></workout_file>");
        let doc = Document::parse(&xml).unwrap();
        WorkoutParser::new().get_workout_blocks(&doc).unwrap()
    }

    fn sample_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/workouts/sample.xml")
    }
}
