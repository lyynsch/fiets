use crate::record::{Recording, TimeSeries, WorkoutRecord};

/** How long a value stands for the seconds after it, when the next one is late or missing */
const MAX_HOLD_MS: u64 = 3_000;
/**
 * The longest gap between two values bridged with a straight line, as intervals.icu does: a
 * Bluetooth dropout, not a stop, since stops are pauses. A longer gap is left out.
 */
const MAX_INTERPOLATED_GAP_MS: u64 = 30_000;
/** The rolling average normalized power is built from */
const NP_WINDOW_S: usize = 30;
/** Seconds looked at, at most: a longer workout time is a damaged record, not a ride */
const MAX_SECONDS: u64 = 7 * 24 * 3_600;

/**
 * What a ride amounts to, over its workout time (pauses left out). A value the devices never
 * sent is None, not 0: a ride without a heart rate monitor has no heart rate.
 *
 * Averages are per second of workout time: each value stands until the next one, for at most
 * `MAX_HOLD_MS`. A gap of up to `MAX_INTERPOLATED_GAP_MS` is bridged with a straight line
 * after that; a longer one is left out, neither 0 nor ridden on. Negative power counts as 0.
 */
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RideStats {
    /** The trainer's distance increases added up, m, so a counter that restarts at 0 is fine */
    pub distance_m: Option<u32>,
    /** W */
    pub average_power_w: Option<f64>,
    /** W */
    pub max_power_w: Option<i16>,
    /** W: the fourth-power mean of the 30 s rolling average power, from 30 s of power on */
    pub normalized_power_w: Option<f64>,
    /** Normalized power over FTP */
    pub intensity_factor: Option<f64>,
    /** Training stress score: an hour at FTP is 100 */
    pub training_stress_score: Option<f64>,
    /** kJ */
    pub work_kj: Option<f64>,
    /** bpm, the seconds with skin contact */
    pub average_heart_rate_bpm: Option<f64>,
    /** bpm */
    pub max_heart_rate_bpm: Option<u16>,
    /** rpm, stopped pedalling included */
    pub average_cadence_rpm: Option<f64>,
}

impl RideStats {
    pub fn of(record: &WorkoutRecord) -> RideStats {
        let recording = &record.recording;
        let seconds = record.workout_ms().div_ceil(1_000).min(MAX_SECONDS);
        let series = &recording.series;

        let power = active(recording, &series.power_w);
        let power_per_second = per_second(
            power
                .iter()
                .map(|(at, watts)| (*at, Some(f64::from((**watts).max(0))))),
            seconds,
        );
        let normalized_power_w = normalized_power(&power_per_second);
        let intensity_factor = normalized_power_w
            .zip(ftp(recording))
            .map(|(np, ftp)| np / ftp);
        let training_stress_score = normalized_power_w
            .zip(intensity_factor)
            .zip(ftp(recording))
            .map(|((np, intensity), ftp)| {
                power_per_second.len() as f64 * np * intensity / (ftp * 3_600.0) * 100.0
            });

        let heart_rate = active(recording, &series.heart_rate_bpm);
        let cadence = active(recording, &series.cadence_rpm);

        RideStats {
            distance_m: distance(recording, &series.distance_m),
            average_power_w: mean(&power_per_second),
            max_power_w: power.iter().map(|(_, watts)| **watts).max(),
            normalized_power_w,
            intensity_factor,
            training_stress_score,
            work_kj: (!power_per_second.is_empty())
                .then(|| power_per_second.iter().sum::<f64>() / 1_000.0),
            average_heart_rate_bpm: mean(&per_second(
                heart_rate.iter().map(|(at, bpm)| (*at, bpm.map(f64::from))),
                seconds,
            )),
            max_heart_rate_bpm: heart_rate.iter().filter_map(|(_, bpm)| **bpm).max(),
            average_cadence_rpm: mean(&per_second(
                cadence
                    .iter()
                    .map(|(at, rpm)| (*at, rpm.is_finite().then_some(f64::from(**rpm)))),
                seconds,
            )),
        }
    }
}

/**
 * The series' points outside the pauses, at their workout time.
 */
fn active<'a, T>(recording: &Recording, series: &'a TimeSeries<T>) -> Vec<(u64, &'a T)> {
    series
        .points()
        .filter(|(t_ms, _)| !is_paused(recording, *t_ms))
        .map(|(t_ms, value)| (recording.workout_ms(t_ms), value))
        .collect()
}

fn is_paused(recording: &Recording, t_ms: u64) -> bool {
    recording
        .pauses
        .iter()
        .any(|pause| pause.start_ms <= t_ms && pause.end_ms.is_none_or(|end| t_ms < end))
}

/**
 * The present values of `seconds` seconds of workout time, one per second, at the middle of
 * each second: the latest value while it is at most `MAX_HOLD_MS` old, then the straight line
 * to the next value if that comes within `MAX_INTERPOLATED_GAP_MS`. None is a value known to
 * be missing (a heart rate without skin contact): nothing stands for it, and no line leads
 * from or to it. `points` are in order.
 */
fn per_second(points: impl IntoIterator<Item = (u64, Option<f64>)>, seconds: u64) -> Vec<f64> {
    let mut values = Vec::new();
    let mut points = points.into_iter().peekable();
    let mut latest: Option<(u64, Option<f64>)> = None;
    for second in 0..seconds {
        let at = second.saturating_mul(1_000).saturating_add(500);
        while let Some(point) = points.next_if(|(point_at, _)| *point_at <= at) {
            latest = Some(point);
        }
        let Some((from_at, Some(from))) = latest else {
            continue;
        };
        if at - from_at <= MAX_HOLD_MS {
            values.push(from);
        } else if let Some(&(to_at, Some(to))) = points.peek() {
            let gap = to_at - from_at;
            if gap <= MAX_INTERPOLATED_GAP_MS {
                let share = (at - from_at) as f64 / gap as f64;
                values.push(from + (to - from) * share);
            }
        }
    }
    values
}

fn mean(values: &[f64]) -> Option<f64> {
    (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
}

fn normalized_power(per_second: &[f64]) -> Option<f64> {
    if per_second.len() < NP_WINDOW_S {
        return None;
    }
    let rolling: Vec<f64> = per_second
        .windows(NP_WINDOW_S)
        .map(|window| window.iter().sum::<f64>() / NP_WINDOW_S as f64)
        .collect();
    let fourth_powers = rolling
        .iter()
        .map(|average| average.powi(4))
        .collect::<Vec<_>>();
    mean(&fourth_powers).map(|mean| mean.powf(0.25))
}

fn ftp(recording: &Recording) -> Option<f64> {
    (recording.ftp_w > 0).then_some(f64::from(recording.ftp_w))
}

/**
 * The increases from one reported total to the next, added up. A drop (the trainer started
 * again from 0) adds nothing, nor does what was ridden during a pause.
 */
fn distance(recording: &Recording, series: &TimeSeries<u32>) -> Option<u32> {
    if series.is_empty() {
        return None;
    }
    let increases = series
        .points()
        .zip(series.points().skip(1))
        .filter(|(_, (t_ms, _))| !is_paused(recording, *t_ms))
        .map(|((_, from), (_, to))| to.saturating_sub(*from))
        .fold(0, u32::saturating_add);
    Some(increases)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::record::{Pause, RecordEnd, Series};
    use crate::workout_parser::Workout;

    #[test]
    fn constant_power_is_its_own_average_and_normalized_power() {
        let record = ride(600, |series| {
            for second in 0..600 {
                series.power_w.push(second * 1_000, 200);
            }
        });

        let stats = RideStats::of(&record);

        assert_eq!(stats.average_power_w, Some(200.0));
        assert_near(stats.normalized_power_w, 200.0);
        assert_near(stats.intensity_factor, 0.8);
        // 10 min at 80 % FTP: 1/6 h × 0.8² × 100
        assert_near(stats.training_stress_score, 600.0 / 3_600.0 * 0.64 * 100.0);
        assert_near(stats.work_kj, 120.0);
        assert_eq!(stats.max_power_w, Some(200));
    }

    #[test]
    fn an_hour_at_ftp_is_100_tss() {
        let record = ride(3_600, |series| {
            for second in 0..3_600 {
                series.power_w.push(second * 1_000, 250);
            }
        });

        assert_near(RideStats::of(&record).training_stress_score, 100.0);
    }

    #[test]
    fn surges_make_normalized_power_higher_than_the_average() {
        let record = ride(600, |series| {
            for second in 0..600 {
                let watts = if (second / 60) % 2 == 0 { 100 } else { 300 };
                series.power_w.push(second * 1_000, watts);
            }
        });

        let stats = RideStats::of(&record);

        assert_eq!(stats.average_power_w, Some(200.0));
        assert!(stats.normalized_power_w.unwrap() > 220.0, "{stats:?}");
    }

    #[test]
    fn a_ride_without_values_has_none() {
        let stats = RideStats::of(&ride(600, |_| {}));

        assert_eq!(stats, RideStats::default());
    }

    #[test]
    fn a_short_ride_has_no_normalized_power() {
        let record = ride(20, |series| {
            for second in 0..20 {
                series.power_w.push(second * 1_000, 150);
            }
        });

        let stats = RideStats::of(&record);

        assert_eq!(stats.average_power_w, Some(150.0));
        assert_eq!(stats.normalized_power_w, None);
        assert_eq!(stats.training_stress_score, None);
    }

    #[test]
    fn values_during_a_pause_do_not_count() {
        // 10 s at 100 W, paused 10 s at 400 W, 10 s at 200 W: workout time 20 s.
        let mut record = ride(30, |series| {
            for second in 0..30 {
                let watts = match second {
                    0..10 => 100,
                    10..20 => 400,
                    _ => 200,
                };
                series.power_w.push(second * 1_000, watts);
                series
                    .heart_rate_bpm
                    .push(second * 1_000, Some(watts as u16));
            }
        });
        record.recording.pauses = vec![Pause {
            start_ms: 10_000,
            end_ms: Some(20_000),
        }];
        record.paused_ms = 10_000;

        let stats = RideStats::of(&record);

        assert_eq!(stats.average_power_w, Some(150.0));
        assert_eq!(stats.max_power_w, Some(200));
        assert_eq!(stats.max_heart_rate_bpm, Some(200));
    }

    #[test]
    fn a_dropout_of_up_to_30_s_is_bridged() {
        // 150 W with 20 s missing in the middle
        let record = ride(60, |series| {
            for second in (0..20).chain(40..60) {
                series.power_w.push(second * 1_000, 150);
            }
        });

        let stats = RideStats::of(&record);

        assert_eq!(stats.average_power_w, Some(150.0));
        assert_near(stats.work_kj, 60.0 * 150.0 / 1_000.0);
    }

    #[test]
    fn a_bridged_dropout_follows_a_straight_line() {
        // 100 W at 0 s, 300 W at 20 s: 3 s held, then the line
        let record = ride(4, |series| {
            series.power_w.push(0, 100);
            series.power_w.push(20_000, 300);
        });

        let stats = RideStats::of(&record);

        // 100, 100, 100, then 3.5 s along the line: 100 + 200 × 3.5 / 20
        assert_near(stats.average_power_w, (300.0 + 135.0) / 4.0);
    }

    #[test]
    fn no_line_leads_to_or_from_a_value_known_to_be_missing() {
        let record = ride(30, |series| {
            series.heart_rate_bpm.push(0, Some(120));
            series.heart_rate_bpm.push(10_000, None);
            series.heart_rate_bpm.push(20_000, Some(140));
        });

        let stats = RideStats::of(&record);

        // 120 for 3 s (and nothing up to the None), nothing until 140, which holds 3 s
        assert_eq!(
            stats.average_heart_rate_bpm,
            Some((3.0 * 120.0 + 3.0 * 140.0) / 6.0)
        );
    }

    #[test]
    fn a_dropout_longer_than_30_s_is_left_out() {
        // 200 W for 10 s, nothing for 50 s, then 100 W for 10 s.
        let record = ride(70, |series| {
            for second in 0..10 {
                series.power_w.push(second * 1_000, 200);
            }
            for second in 60..70 {
                series.power_w.push(second * 1_000, 100);
            }
        });

        let stats = RideStats::of(&record);

        // 12 s of 200 W (10 s, and 2 s more within the hold), 10 s of 100 W
        assert_near(stats.average_power_w, (12.0 * 200.0 + 10.0 * 100.0) / 22.0);
    }

    #[test]
    fn heart_rate_without_contact_and_negative_power_are_left_out() {
        let record = ride(4, |series| {
            series.heart_rate_bpm.push(0, Some(120));
            series.heart_rate_bpm.push(1_000, None);
            series.heart_rate_bpm.push(2_000, Some(140));
            series.heart_rate_bpm.push(3_000, None);
            series.power_w.push(0, -20);
            series.power_w.push(1_000, 100);
        });

        let stats = RideStats::of(&record);

        assert_eq!(stats.max_heart_rate_bpm, Some(140));
        // A None ends the value before it: 120, -, 140, -
        assert_eq!(stats.average_heart_rate_bpm, Some(130.0));
        assert_eq!(stats.max_power_w, Some(100));
        assert_eq!(stats.average_power_w, Some(75.0), "0, 100, 100, 100");
    }

    #[test]
    fn distance_adds_up_the_increases_across_a_restart_of_the_counter() {
        let record = ride(60, |series| {
            for (t_ms, total) in [(0, 1_000), (10_000, 1_100), (20_000, 0), (30_000, 50)] {
                series.distance_m.push(t_ms, total);
            }
        });

        assert_eq!(RideStats::of(&record).distance_m, Some(150));
    }

    proptest! {
        #[test]
        fn never_panics_and_keeps_averages_within_the_values(
            seconds in 0u64..2_000,
            power in prop::collection::vec((0u64..2_000_000, any::<i16>()), 0..200),
            heart_rate in prop::collection::vec((0u64..2_000_000, prop::option::of(any::<u16>())), 0..50),
            distance in prop::collection::vec((0u64..2_000_000, any::<u32>()), 0..50),
            ftp_w in any::<u16>(),
        ) {
            let mut record = ride(seconds, |series| {
                for (t_ms, watts) in sorted(power) {
                    series.power_w.push(t_ms, watts);
                }
                for (t_ms, bpm) in sorted(heart_rate) {
                    series.heart_rate_bpm.push(t_ms, bpm);
                }
                for (t_ms, total) in sorted(distance) {
                    series.distance_m.push(t_ms, total);
                }
            });
            record.recording.ftp_w = ftp_w;

            let stats = RideStats::of(&record);

            if let (Some(average), Some(max)) = (stats.average_power_w, stats.max_power_w) {
                prop_assert!(average >= 0.0 && average <= f64::from(max.max(0)) + 1e-9);
            }
            if let (Some(np), Some(max)) = (stats.normalized_power_w, stats.max_power_w) {
                prop_assert!(np <= f64::from(max.max(0)) + 1e-6);
            }
            if ftp_w == 0 {
                prop_assert_eq!(stats.training_stress_score, None);
            }
        }
    }

    fn sorted<T>(mut points: Vec<(u64, T)>) -> Vec<(u64, T)> {
        points.sort_by_key(|(t_ms, _)| *t_ms);
        points
    }

    /** A record of `seconds` without pauses, at FTP 250, with the series `fill` adds */
    fn ride(seconds: u64, fill: impl FnOnce(&mut Series)) -> WorkoutRecord {
        let mut series = Series::default();
        fill(&mut series);
        WorkoutRecord {
            recording: Recording {
                workout: Workout {
                    name: "Ride".into(),
                    blocks: vec![],
                    cues: vec![],
                },
                ftp_w: 250,
                started_at: 0,
                pauses: vec![],
                intensities: vec![],
                skips: vec![],
                step_changes: vec![],
                series,
            },
            end: RecordEnd::Finished,
            ended_at: 0,
            elapsed_ms: seconds * 1_000,
            paused_ms: 0,
        }
    }

    fn assert_near(value: Option<f64>, expected: f64) {
        let value = value.unwrap();
        assert!((value - expected).abs() < 1e-6, "{value} is not {expected}");
    }
}
