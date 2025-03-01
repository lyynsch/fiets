use std::{borrow::Borrow, default, error::Error, fs, path::Path, str::FromStr};

use roxmltree::{Document, Node};
use tauri::utils::config::parse;

static LOGGER_TARGET: &str = "WorkoutParser";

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

    pub fn parse(&self, file_path: &Path) -> Result<Vec<Block>, Box<dyn Error>>  {
        let file = self.read_file(&file_path);

        if file.is_err() {
            return Err(file.unwrap_err());
        }

        let file_content = file.unwrap();
        let parse_result = roxmltree::Document::parse(&file_content);
        if parse_result.is_err() {
            panic!("Could not parse workout file");
        }
        
        let doc = parse_result.unwrap();
        
        self.get_workout_blocks(&doc)
    }

    fn get_workout_blocks(&self, document: &Document) -> Result<Vec<Block>, Box<dyn Error>> {
        let workout_root_opt = document.descendants().find(|node| node.has_tag_name("workout"));
        if workout_root_opt.is_none() {
            panic!("Did not find workout root element.")
        }
        
        let workout_root = workout_root_opt.unwrap();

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

                    if power.is_some() && duration.is_some() {
                        log::debug!(target: &LOGGER_TARGET, "Add SteadyState");
                        res.push(Block::SteadyState { duration_ms: WorkoutParser::ms_to_sec(duration.unwrap()), power: power.unwrap() })
                    }
                }
                "Ramp" => {
                    let duration = self.get_attr::<u64>(&block, "Duration");
                    let power_low = self.get_attr::<f64>(&block, "PowerLow");
                    let power_high = self.get_attr::<f64>(&block, "PowerHigh");

                    if power_low.is_some() && power_high.is_some() && duration.is_some() {
                        log::debug!(target: &LOGGER_TARGET,"Add Ramp");
                        res.push(Block::Ramp { 
                            duration_ms: WorkoutParser::ms_to_sec(duration.unwrap()), 
                            power_low: power_low.unwrap(), 
                            power_high: power_high.unwrap() 
                        })
                    }
                }
                "IntervalsT" => {
                    let repeat = self.get_attr::<u8>(&block, "Repeat");
                    let on_duration = self.get_attr::<u64>(&block, "OnDuration");
                    let on_power = self.get_attr::<f64>(&block, "OnPower");
                    let off_duration = self.get_attr::<u64>(&block, "OffDuration");
                    let off_power = self.get_attr::<f64>(&block, "OffPower");

                    if repeat.is_some() && on_duration.is_some() && on_power.is_some() && off_duration.is_some() && off_power.is_some() {
                        log::debug!(target: &LOGGER_TARGET, "Add IntervalsT");
                        res.push(Block::Interval { 
                            repeat: repeat.unwrap(), 
                            on_power: on_power.unwrap(), 
                            on_duration_ms: WorkoutParser::ms_to_sec(on_duration.unwrap()), 
                            off_power: off_power.unwrap(), 
                            off_duration_ms: WorkoutParser::ms_to_sec(off_duration.unwrap()) 
                        });
                    }
                }
                "FreeRide" => {
                    let duration = self.get_attr::<u64>(&block, "Duration");

                    if duration.is_some() {
                        log::debug!(target: &LOGGER_TARGET, "Add FreeRide");
                        res.push(Block::FreeRide { duration_ms: WorkoutParser::ms_to_sec(duration.unwrap()) })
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

    fn read_file(&self, path: &Path) -> Result<String, Box<dyn Error>> {
        let file_result = fs::read_to_string(path);
        if file_result.is_err() {
            panic!("Could not read workout file");
        }

        Ok(file_result.unwrap())
    }

    fn get_attr<T>(&self, n: &Node, attr: &str) -> Option<T> where T: FromStr {
        let dur_opt = n.attribute(attr);
        if dur_opt.is_none() {
            return None;
        }

        let dur_str = dur_opt.unwrap();
        dur_str.parse::<T>().map_or_else(|_| None, |e| Some(e))
    }

    fn ms_to_sec(ms: u64) -> u64 {
        ms * 1_000
    }
}