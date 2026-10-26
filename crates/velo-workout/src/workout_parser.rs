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
    #[error("Line {line}: Velo can't run <{block}> blocks.")]
    UnsupportedBlock { block: String, line: u32 },
    #[error("Line {line}: the {attribute} of <{block}> is missing or invalid.")]
    InvalidAttribute {
        block: String,
        attribute: &'static str,
        line: u32,
    },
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
 * Takes a workout file path and parses the file into separate blocks. A block it can't read
 * fails the whole file: skipping it would move every later block.
 */
impl WorkoutParser {
    pub fn new() -> WorkoutParser {
        WorkoutParser {}
    }

    pub fn parse(&self, file_path: &Path) -> Result<Vec<Block>, WorkoutParserError> {
        let file_content = fs::read_to_string(file_path)?;
        let doc = Document::parse(&file_content)?;

        self.get_workout_blocks(&doc)
    }

    fn get_workout_blocks(&self, document: &Document) -> Result<Vec<Block>, WorkoutParserError> {
        let Some(workout_root) = document
            .descendants()
            .find(|node| node.has_tag_name("workout"))
        else {
            return Err(WorkoutParserError::MissingWorkoutRoot);
        };

        let mut res: Vec<Block> = vec![];
        for node in workout_root.children().filter(Node::is_element) {
            let element = BlockElement { document, node };
            if let Some(block) = element.block()? {
                log::debug!(target: &LOGGER_TARGET, "Add {} as {block:?}", element.name());
                res.push(block);
            }
        }

        log::debug!(target: &LOGGER_TARGET, "Found {} workout blocks", res.len());
        Ok(res)
    }
}

/**
 * A child element of <workout>. Its errors say which element and line.
 */
struct BlockElement<'a, 'input> {
    document: &'a Document<'input>,
    node: Node<'a, 'input>,
}

impl BlockElement<'_, '_> {
    /**
     * The block, None for elements that take no time (text events).
     */
    fn block(&self) -> Result<Option<Block>, WorkoutParserError> {
        let block = match self.name() {
            "SteadyState" => Block::SteadyState {
                duration_ms: self.duration_ms("Duration")?,
                power: self.attr("Power")?,
            },
            // Zwift's Warmup and Cooldown are ramps too, from PowerLow to PowerHigh in either
            // direction.
            "Ramp" | "Warmup" | "Cooldown" => Block::Ramp {
                duration_ms: self.duration_ms("Duration")?,
                power_low: self.attr("PowerLow")?,
                power_high: self.attr("PowerHigh")?,
            },
            "IntervalsT" => Block::Interval {
                repeat: self.attr("Repeat")?,
                on_duration_ms: self.duration_ms("OnDuration")?,
                on_power: self.attr("OnPower")?,
                off_duration_ms: self.duration_ms("OffDuration")?,
                off_power: self.attr("OffPower")?,
            },
            "FreeRide" => Block::FreeRide {
                duration_ms: self.duration_ms("Duration")?,
            },
            // An all-out effort has no target, like a free ride.
            "MaxEffort" => Block::FreeRide {
                duration_ms: self.duration_ms("Duration")?,
            },
            "textevent" => return Ok(None),
            other => {
                return Err(WorkoutParserError::UnsupportedBlock {
                    block: other.to_owned(),
                    line: self.line(),
                })
            }
        };
        Ok(Some(block))
    }

    fn name(&self) -> &str {
        self.node.tag_name().name()
    }

    fn line(&self) -> u32 {
        self.document.text_pos_at(self.node.range().start).row
    }

    fn attr<T: FromStr>(&self, attribute: &'static str) -> Result<T, WorkoutParserError> {
        self.node
            .attribute(attribute)
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| WorkoutParserError::InvalidAttribute {
                block: self.name().to_owned(),
                attribute,
                line: self.line(),
            })
    }

    /**
     * A duration in s, in ms. The value comes from an untrusted file, so a huge one saturates
     * instead of overflowing.
     */
    fn duration_ms(&self, attribute: &'static str) -> Result<u64, WorkoutParserError> {
        let seconds: u64 = self.attr(attribute)?;
        Ok(seconds.saturating_mul(1_000))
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
    fn a_missing_or_invalid_attribute_is_an_error_naming_it() {
        for (block, name, missing) in [
            (r#"<SteadyState Power="0.8"/>"#, "SteadyState", "Duration"),
            (r#"<SteadyState Duration="60"/>"#, "SteadyState", "Power"),
            (r#"<SteadyState Duration="-60" Power="0.8"/>"#, "SteadyState", "Duration"),
            (r#"<SteadyState Duration="1.5" Power="0.8"/>"#, "SteadyState", "Duration"),
            (r#"<SteadyState Duration="60" Power="high"/>"#, "SteadyState", "Power"),
            (r#"<Ramp Duration="60" PowerLow="0.5"/>"#, "Ramp", "PowerHigh"),
            (r#"<Warmup Duration="60" PowerHigh="0.5"/>"#, "Warmup", "PowerLow"),
            (r#"<Cooldown PowerLow="0.5" PowerHigh="0.3"/>"#, "Cooldown", "Duration"),
            (r#"<IntervalsT Repeat="3" OnDuration="30" OffDuration="30" OnPower="1"/>"#, "IntervalsT", "OffPower"),
            (r#"<IntervalsT OnDuration="30" OffDuration="30" OnPower="1" OffPower="0.5"/>"#, "IntervalsT", "Repeat"),
            (r#"<FreeRide Duration=""/>"#, "FreeRide", "Duration"),
            (r#"<MaxEffort/>"#, "MaxEffort", "Duration"),
        ] {
            let error = parse_error(&format!(r#"<FreeRide Duration="1"/>{block}"#));

            assert!(
                matches!(
                    &error,
                    WorkoutParserError::InvalidAttribute { block, attribute, line: 1 }
                        if block == name && *attribute == missing
                ),
                "{block}: {error:?}"
            );
        }
    }

    #[test]
    fn a_repeat_that_does_not_fit_u8_is_an_error() {
        let error = parse_error(
            r#"<IntervalsT Repeat="300" OnDuration="30" OffDuration="30" OnPower="1" OffPower="0.5"/>"#,
        );

        assert_eq!(
            error.to_string(),
            "Line 1: the Repeat of <IntervalsT> is missing or invalid."
        );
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
    fn text_events_are_ignored_and_a_max_effort_is_a_free_ride() {
        let blocks = parse(
            r#"<textevent timeoffset="0" message="Go"/>
               <MaxEffort Duration="20"/>
               <SteadyState Duration="60" Power="0.8"/>"#,
        );

        assert_eq!(
            blocks,
            vec![
                Block::FreeRide { duration_ms: 20_000 },
                Block::SteadyState { duration_ms: 60_000, power: 0.8 },
            ]
        );
    }

    #[test]
    fn an_unknown_block_is_an_error_with_its_line() {
        let error = parse_error(
            r#"<SteadyState Duration="60" Power="0.8"/>
               <SolidState Duration="60" Power="0.8"/>"#,
        );

        assert_eq!(error.to_string(), "Line 2: Velo can't run <SolidState> blocks.");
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
        try_parse(blocks).unwrap()
    }

    fn parse_error(blocks: &str) -> WorkoutParserError {
        try_parse(blocks).unwrap_err()
    }

    fn try_parse(blocks: &str) -> Result<Vec<Block>, WorkoutParserError> {
        let xml = format!("<workout_file><workout>{blocks}</workout></workout_file>");
        let doc = Document::parse(&xml).unwrap();
        WorkoutParser::new().get_workout_blocks(&doc)
    }

    fn sample_path() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/workouts/sample.xml")
    }
}
