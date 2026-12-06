use std::str::FromStr;

use roxmltree::{Document, Node};
use thiserror::Error;

static LOGGER_TARGET: &str = "WorkoutParser";

#[derive(Debug, Error)]
pub enum WorkoutParserError {
    #[error("The workout file is not valid XML: {0}")]
    InvalidXml(#[from] roxmltree::Error),
    #[error("The workout file has no <workout> element.")]
    MissingWorkoutRoot,
    #[error("Line {line}: Fiets can't run <{block}> blocks.")]
    UnsupportedBlock { block: String, line: u32 },
    #[error("Line {line}: the {attribute} of <{block}> is missing or invalid.")]
    InvalidAttribute {
        block: String,
        attribute: &'static str,
        line: u32,
    },
}

/**
 * A stretch of a workout. Powers are fractions of FTP. A cadence (rpm) is the rider's target
 * beside the power, None for none; it is shown, never sent to the trainer.
 */
#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    SteadyState {
        duration_ms: u64,
        power: f64,
        cadence: Option<u16>,
    },
    Ramp {
        duration_ms: u64,
        power_low: f64,
        power_high: f64,
        cadence: Option<u16>,
    },
    Interval {
        repeat: u8,
        on_power: f64,
        on_duration_ms: u64,
        on_cadence: Option<u16>,
        off_power: f64,
        off_duration_ms: u64,
        off_cadence: Option<u16>,
    },
    FreeRide {
        duration_ms: u64,
        cadence: Option<u16>,
    },
    /** `blocks` back to back, `repeat` times: a repeat group, made in the editor */
    Repeat { repeat: u8, blocks: Vec<Block> },
}

/**
 * A workout as the file describes it.
 */
#[derive(Debug, Clone, PartialEq)]
pub struct Workout {
    pub name: String,
    pub blocks: Vec<Block>,
}

impl Block {
    /** How long the block lasts, ms. Durations come from a file, so the sum saturates. */
    pub fn duration_ms(&self) -> u64 {
        match self {
            Block::SteadyState { duration_ms, .. }
            | Block::Ramp { duration_ms, .. }
            | Block::FreeRide { duration_ms, .. } => *duration_ms,
            Block::Interval {
                repeat,
                on_duration_ms,
                off_duration_ms,
                ..
            } => on_duration_ms
                .saturating_add(*off_duration_ms)
                .saturating_mul(u64::from(*repeat)),
            Block::Repeat { repeat, blocks } => {
                total_duration_ms(blocks).saturating_mul(u64::from(*repeat))
            }
        }
    }
}

impl Workout {
    /** How long the whole workout lasts, ms: its blocks back to back, saturating. */
    pub fn duration_ms(&self) -> u64 {
        total_duration_ms(&self.blocks)
    }
}

/** `blocks` back to back, ms, saturating */
fn total_duration_ms(blocks: &[Block]) -> u64 {
    blocks
        .iter()
        .map(Block::duration_ms)
        .fold(0, u64::saturating_add)
}

#[derive(Debug, Default)]
pub struct WorkoutParser {}

/**
 * Parses the text of a workout file into its name and blocks. A block it can't read fails the
 * whole file: skipping it would move every later block.
 */
impl WorkoutParser {
    pub fn new() -> WorkoutParser {
        WorkoutParser {}
    }

    /**
     * The name comes from `<name>`, or is `fallback_name` (the file name, say) when that is
     * missing or empty.
     */
    pub fn parse(&self, xml: &str, fallback_name: &str) -> Result<Workout, WorkoutParserError> {
        let doc = Document::parse(xml)?;
        let blocks = self.get_workout_blocks(&doc)?;
        let name = workout_name(&doc).unwrap_or(fallback_name).to_owned();

        Ok(Workout { name, blocks })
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
 * The trimmed text of the root's <name>, None if it is missing or blank.
 */
fn workout_name<'a>(document: &'a Document) -> Option<&'a str> {
    document
        .root_element()
        .children()
        .find(|node| node.has_tag_name("name"))
        .and_then(|node| node.text())
        .map(str::trim)
        .filter(|name| !name.is_empty())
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
                power: self.steady_power()?,
                cadence: self.cadence("Cadence")?,
            },
            // Zwift's Warmup and Cooldown are ramps too, from PowerLow to PowerHigh in either
            // direction.
            "Ramp" | "Warmup" | "Cooldown" => Block::Ramp {
                duration_ms: self.duration_ms("Duration")?,
                power_low: self.power("PowerLow")?,
                power_high: self.power("PowerHigh")?,
                cadence: self.cadence("Cadence")?,
            },
            "IntervalsT" => Block::Interval {
                repeat: self.attr("Repeat")?,
                on_duration_ms: self.duration_ms("OnDuration")?,
                on_power: self.power("OnPower")?,
                on_cadence: self.cadence("Cadence")?,
                off_duration_ms: self.duration_ms("OffDuration")?,
                off_power: self.power("OffPower")?,
                off_cadence: self.cadence("CadenceResting")?,
            },
            "FreeRide" => Block::FreeRide {
                duration_ms: self.duration_ms("Duration")?,
                cadence: self.cadence("Cadence")?,
            },
            // An all-out effort has no target, like a free ride.
            "MaxEffort" => Block::FreeRide {
                duration_ms: self.duration_ms("Duration")?,
                cadence: None,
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
            .ok_or_else(|| self.invalid(attribute))
    }

    /**
     * A power as a fraction of FTP. `f64` also parses "NaN" and "inf", which no workout means
     * and which can't be stored as JSON, so they are invalid.
     */
    fn power(&self, attribute: &'static str) -> Result<f64, WorkoutParserError> {
        let power: f64 = self.attr(attribute)?;
        if !power.is_finite() {
            return Err(self.invalid(attribute));
        }
        Ok(power)
    }

    /**
     * A steady block's power: its `Power`, or the middle of `PowerLow` and `PowerHigh`, which
     * intervals.icu writes for a step with a range ("75-85%").
     */
    fn steady_power(&self) -> Result<f64, WorkoutParserError> {
        if self.node.attribute("Power").is_some() || self.node.attribute("PowerLow").is_none() {
            return self.power("Power");
        }
        Ok((self.power("PowerLow")? + self.power("PowerHigh")?) / 2.0)
    }

    /**
     * A target cadence in rpm, None when the attribute is missing or 0. Zwift writes whole
     * numbers; a fraction is rounded.
     */
    fn cadence(&self, attribute: &'static str) -> Result<Option<u16>, WorkoutParserError> {
        let Some(value) = self.node.attribute(attribute) else {
            return Ok(None);
        };
        let rpm: f64 = value.trim().parse().map_err(|_| self.invalid(attribute))?;
        if !rpm.is_finite() || !(0.0..=f64::from(u16::MAX)).contains(&rpm) {
            return Err(self.invalid(attribute));
        }
        // In range and finite, so the cast is lossless.
        let rpm = rpm.round() as u16;
        Ok((rpm > 0).then_some(rpm))
    }

    fn invalid(&self, attribute: &'static str) -> WorkoutParserError {
        WorkoutParserError::InvalidAttribute {
            block: self.name().to_owned(),
            attribute,
            line: self.line(),
        }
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
        let workout = WorkoutParser::new().parse(SAMPLE, "sample").unwrap();

        assert_eq!(workout.name, "sample", "the sample's <name/> is empty");
        assert_eq!(
            workout.blocks,
            vec![
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.605,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 300_000,
                    power_low: 0.25,
                    power_high: 0.75,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 300_000,
                    power_low: 0.75,
                    power_high: 0.25,
                    cadence: None
                },
                Block::Interval {
                    repeat: 3,
                    on_power: 1.0,
                    on_duration_ms: 30_000,
                    off_power: 0.5,
                    off_duration_ms: 120_000,
                    on_cadence: None,
                    off_cadence: None,
                },
                Block::FreeRide {
                    duration_ms: 600_000,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 1.194,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.901,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.763,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 300_000,
                    power: 0.605,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn a_workout_lasts_as_long_as_its_blocks() {
        let workout = WorkoutParser::new().parse(SAMPLE, "sample").unwrap();

        assert_eq!(
            workout.blocks[3].duration_ms(),
            3 * 150_000,
            "an interval's repeats"
        );
        assert_eq!(workout.duration_ms(), 3_150_000);
    }

    #[test]
    fn a_workout_too_long_to_count_lasts_the_longest_duration() {
        let workout = Workout {
            name: "Long".into(),
            blocks: vec![
                Block::FreeRide {
                    duration_ms: u64::MAX,
                    cadence: None,
                },
                Block::Interval {
                    repeat: 2,
                    on_power: 1.0,
                    on_duration_ms: u64::MAX,
                    off_power: 0.5,
                    off_duration_ms: 1,
                    on_cadence: None,
                    off_cadence: None,
                },
            ],
        };

        assert_eq!(workout.blocks[1].duration_ms(), u64::MAX);
        assert_eq!(workout.duration_ms(), u64::MAX);
    }

    #[test]
    fn a_steady_state_with_a_range_is_at_its_middle() {
        assert_eq!(
            parse(r#"<SteadyState Duration="300" PowerLow="0.75" PowerHigh="0.85"/>"#),
            vec![Block::SteadyState {
                duration_ms: 300_000,
                power: 0.8,
                cadence: None,
            }]
        );
    }

    #[test]
    fn steady_state_has_duration_and_power() {
        assert_eq!(
            parse(r#"<SteadyState Duration="60" Power="0.8"/>"#),
            vec![Block::SteadyState {
                duration_ms: 60_000,
                power: 0.8,
                cadence: None
            }]
        );
    }

    #[test]
    fn ramp_has_duration_and_both_powers() {
        assert_eq!(
            parse(r#"<Ramp Duration="120" PowerLow="0.5" PowerHigh="0.9"/>"#),
            vec![Block::Ramp {
                duration_ms: 120_000,
                power_low: 0.5,
                power_high: 0.9,
                cadence: None
            }]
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
                Block::Ramp {
                    duration_ms: 600_000,
                    power_low: 0.25,
                    power_high: 0.75,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 60_000,
                    power_low: 0.75,
                    power_high: 0.5,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 300_000,
                    power_low: 0.75,
                    power_high: 0.25,
                    cadence: None
                },
                Block::Ramp {
                    duration_ms: 30_000,
                    power_low: 0.4,
                    power_high: 0.6,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn intervals_have_all_fields() {
        assert_eq!(
            parse(
                r#"<IntervalsT Repeat="5" OnDuration="40" OffDuration="20" OnPower="1.2" OffPower="0.4"/>"#
            ),
            vec![Block::Interval {
                repeat: 5,
                on_power: 1.2,
                on_duration_ms: 40_000,
                off_power: 0.4,
                off_duration_ms: 20_000,
                on_cadence: None,
                off_cadence: None,
            }]
        );
    }

    #[test]
    fn free_ride_has_duration() {
        assert_eq!(
            parse(r#"<FreeRide Duration="600" FlatRoad="0"/>"#),
            vec![Block::FreeRide {
                duration_ms: 600_000,
                cadence: None
            }]
        );
    }

    #[test]
    fn cadence_targets_are_read_and_zero_is_none() {
        let blocks = parse(
            r#"<SteadyState Duration="60" Power="0.8" Cadence="90"/>
               <Warmup Duration="60" PowerLow="0.4" PowerHigh="0.6" Cadence="85.4"/>
               <IntervalsT Repeat="2" OnDuration="30" OffDuration="30" OnPower="1.2" OffPower="0.5" Cadence="110" CadenceResting="80"/>
               <FreeRide Duration="60" Cadence="0"/>"#,
        );

        assert_eq!(
            blocks,
            vec![
                Block::SteadyState {
                    duration_ms: 60_000,
                    power: 0.8,
                    cadence: Some(90)
                },
                Block::Ramp {
                    duration_ms: 60_000,
                    power_low: 0.4,
                    power_high: 0.6,
                    cadence: Some(85)
                },
                Block::Interval {
                    repeat: 2,
                    on_power: 1.2,
                    on_duration_ms: 30_000,
                    on_cadence: Some(110),
                    off_power: 0.5,
                    off_duration_ms: 30_000,
                    off_cadence: Some(80),
                },
                Block::FreeRide {
                    duration_ms: 60_000,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn an_invalid_cadence_is_an_error_naming_it() {
        for block in [
            r#"<SteadyState Duration="60" Power="0.8" Cadence="fast"/>"#,
            r#"<SteadyState Duration="60" Power="0.8" Cadence="-5"/>"#,
            r#"<SteadyState Duration="60" Power="0.8" Cadence="NaN"/>"#,
            r#"<SteadyState Duration="60" Power="0.8" Cadence="70000"/>"#,
        ] {
            let error = parse_error(block);

            assert_eq!(
                error.to_string(),
                "Line 1: the Cadence of <SteadyState> is missing or invalid.",
                "{block}"
            );
        }
    }

    #[test]
    fn a_repeat_group_lasts_its_blocks_times_its_repeats() {
        let group = Block::Repeat {
            repeat: 3,
            blocks: vec![
                Block::SteadyState {
                    duration_ms: 60_000,
                    power: 1.0,
                    cadence: None,
                },
                Block::FreeRide {
                    duration_ms: 30_000,
                    cadence: None,
                },
            ],
        };

        assert_eq!(group.duration_ms(), 270_000);
    }

    #[test]
    fn a_missing_or_invalid_attribute_is_an_error_naming_it() {
        for (block, name, missing) in [
            (r#"<SteadyState Power="0.8"/>"#, "SteadyState", "Duration"),
            (r#"<SteadyState Duration="60"/>"#, "SteadyState", "Power"),
            (
                r#"<SteadyState Duration="-60" Power="0.8"/>"#,
                "SteadyState",
                "Duration",
            ),
            (
                r#"<SteadyState Duration="1.5" Power="0.8"/>"#,
                "SteadyState",
                "Duration",
            ),
            (
                r#"<SteadyState Duration="60" Power="high"/>"#,
                "SteadyState",
                "Power",
            ),
            (
                r#"<Ramp Duration="60" PowerLow="0.5"/>"#,
                "Ramp",
                "PowerHigh",
            ),
            (
                r#"<Warmup Duration="60" PowerHigh="0.5"/>"#,
                "Warmup",
                "PowerLow",
            ),
            (
                r#"<Cooldown PowerLow="0.5" PowerHigh="0.3"/>"#,
                "Cooldown",
                "Duration",
            ),
            (
                r#"<IntervalsT Repeat="3" OnDuration="30" OffDuration="30" OnPower="1"/>"#,
                "IntervalsT",
                "OffPower",
            ),
            (
                r#"<IntervalsT OnDuration="30" OffDuration="30" OnPower="1" OffPower="0.5"/>"#,
                "IntervalsT",
                "Repeat",
            ),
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
    fn a_negative_power_parses() {
        assert_eq!(
            parse(r#"<SteadyState Duration="60" Power="-1"/>"#),
            vec![Block::SteadyState {
                duration_ms: 60_000,
                power: -1.0,
                cadence: None
            }]
        );
    }

    #[test]
    fn a_power_that_is_not_a_finite_number_is_invalid() {
        for (block, attribute) in [
            (r#"<SteadyState Duration="60" Power="NaN"/>"#, "Power"),
            (r#"<SteadyState Duration="60" Power="inf"/>"#, "Power"),
            (
                r#"<Ramp Duration="60" PowerLow="-infinity" PowerHigh="1"/>"#,
                "PowerLow",
            ),
            (
                r#"<Warmup Duration="60" PowerLow="0.5" PowerHigh="nan"/>"#,
                "PowerHigh",
            ),
            (
                r#"<IntervalsT Repeat="2" OnDuration="30" OffDuration="30" OnPower="Infinity" OffPower="0.5"/>"#,
                "OnPower",
            ),
            (
                r#"<IntervalsT Repeat="2" OnDuration="30" OffDuration="30" OnPower="1" OffPower="NAN"/>"#,
                "OffPower",
            ),
        ] {
            let error = parse_error(block);

            assert!(
                matches!(&error, WorkoutParserError::InvalidAttribute { attribute: a, .. } if *a == attribute),
                "{block}: {error:?}"
            );
        }
    }

    #[test]
    fn the_name_comes_from_the_name_element() {
        let workout = WorkoutParser::new()
            .parse(
                r#"<workout_file><name>  Sweet spot 3x10  </name><workout/></workout_file>"#,
                "file name",
            )
            .unwrap();

        assert_eq!(workout.name, "Sweet spot 3x10");
    }

    #[test]
    fn a_missing_or_blank_name_falls_back() {
        for xml in [
            "<workout_file><workout/></workout_file>",
            "<workout_file><name/><workout/></workout_file>",
            "<workout_file><name> </name><workout/></workout_file>",
        ] {
            let workout = WorkoutParser::new().parse(xml, "file name").unwrap();

            assert_eq!(workout.name, "file name", "{xml}");
        }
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
                Block::FreeRide {
                    duration_ms: u64::MAX,
                    cadence: None
                },
                Block::FreeRide {
                    duration_ms: u64::MAX,
                    cadence: None
                },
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
                Block::FreeRide {
                    duration_ms: 20_000,
                    cadence: None
                },
                Block::SteadyState {
                    duration_ms: 60_000,
                    power: 0.8,
                    cadence: None
                },
            ]
        );
    }

    #[test]
    fn an_unknown_block_is_an_error_with_its_line() {
        let error = parse_error(
            r#"<SteadyState Duration="60" Power="0.8"/>
               <SolidState Duration="60" Power="0.8"/>"#,
        );

        assert_eq!(
            error.to_string(),
            "Line 2: Fiets can't run <SolidState> blocks."
        );
    }

    #[test]
    fn invalid_xml_is_an_error() {
        let result = WorkoutParser::new().parse("<workout_file><workout>", "broken");

        assert!(matches!(result, Err(WorkoutParserError::InvalidXml(_))));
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

    const SAMPLE: &str = include_str!("../../../assets/workouts/sample.xml");
}
