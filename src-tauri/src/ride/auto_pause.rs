use std::time::Duration;

use fiets_workout::record::{Measurement, TrainerMeasurement};
use fiets_workout::runner::{Command, Phase};
use tokio::time::Instant;

/**
 * How long the rider has stopped pedalling before the workout pauses: long enough for a
 * stand-up or a missed record, short enough that the workout doesn't run on without them.
 */
pub const STOPPED_AFTER: Duration = Duration::from_secs(3);
/** Slower than this counts as not pedalling: a crank turned by hand, a flywheel running down */
const PEDALLING_MIN_RPM: f32 = 10.0;
/** The same for a trainer that sends no cadence, in W */
const PEDALLING_MIN_POWER_W: i16 = 10;

/**
 * Starts the workout once the rider pedals and pauses it while they don't, from the trainer's
 * measurements. The workout starts running; the first measurement without pedalling pauses it
 * until they start. Later, it pauses after `STOPPED_AFTER` without pedalling and resumes as
 * soon as they pedal again.
 *
 * Only its own pauses are resumed: a pause of the rider's (in the app or on the trainer) stays
 * until they resume. A resume of the rider's while they don't pedal (a trainer whose cadence
 * and power never show it) isn't undone either: nothing pauses until they have pedalled again.
 * Without measurements nothing happens, so a trainer that sends neither runs as before.
 */
#[derive(Debug)]
pub struct AutoPause {
    /** The phase seen last, to tell the transitions apart */
    phase: Phase,
    /** The workout is paused by this, or a pause of this is on its way */
    paused: bool,
    /** A resume of this is on its way */
    resuming: bool,
    /** No pedalling yet since the start: the first measurement without it pauses at once */
    waiting_to_start: bool,
    /** The last measurement with pedalling since the workout last ran again */
    last_pedalling: Option<Instant>,
}

impl Default for AutoPause {
    fn default() -> AutoPause {
        AutoPause {
            phase: Phase::Running,
            paused: false,
            resuming: false,
            waiting_to_start: true,
            last_pedalling: None,
        }
    }
}

impl AutoPause {
    /**
     * Takes in a new phase of the workout's.
     */
    pub fn on_phase(&mut self, phase: Phase) {
        if self.phase == Phase::Paused && phase == Phase::Running {
            if !self.resuming {
                // The rider resumed: leave them be until they pedal.
                self.waiting_to_start = false;
                self.last_pedalling = None;
            }
            self.paused = false;
            self.resuming = false;
        }
        self.phase = phase;
    }

    /**
     * Takes in a measurement at `now`: the command to send for it, if any.
     */
    pub fn on_measurement(&mut self, measurement: &Measurement, now: Instant) -> Option<Command> {
        let Measurement::Trainer(trainer) = measurement else {
            return None;
        };
        let pedalling = is_pedalling(trainer)?;
        match self.phase {
            Phase::Paused if pedalling && self.paused && !self.resuming => {
                self.waiting_to_start = false;
                self.last_pedalling = Some(now);
                self.resuming = true;
                Some(Command::Resume)
            }
            Phase::Running if pedalling => {
                self.waiting_to_start = false;
                self.last_pedalling = Some(now);
                None
            }
            Phase::Running if !self.paused && self.stopped_pedalling(now) => {
                self.paused = true;
                Some(Command::Pause)
            }
            _ => None,
        }
    }

    /**
     * Whether the workout is paused until the rider pedals.
     */
    pub fn waits_for_pedalling(&self) -> bool {
        self.phase == Phase::Paused && self.paused
    }

    fn stopped_pedalling(&self, now: Instant) -> bool {
        match self.last_pedalling {
            Some(last) => now.saturating_duration_since(last) >= STOPPED_AFTER,
            None => self.waiting_to_start,
        }
    }
}

/**
 * Whether the rider pedals, by the cadence or else the power. None if the trainer sent neither.
 */
fn is_pedalling(measurement: &TrainerMeasurement) -> Option<bool> {
    match (measurement.cadence_rpm, measurement.power_w) {
        (Some(rpm), _) => Some(rpm >= PEDALLING_MIN_RPM),
        (None, Some(watts)) => Some(watts >= PEDALLING_MIN_POWER_W),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn the_workout_waits_until_the_rider_pedals() {
        let mut auto = AutoPause::default();
        let now = Instant::now();

        assert_eq!(
            auto.on_measurement(&cadence(0.0), now),
            Some(Command::Pause)
        );
        auto.on_phase(Phase::Paused);
        assert!(auto.waits_for_pedalling());
        assert_eq!(auto.on_measurement(&cadence(0.0), now + SECOND), None);

        assert_eq!(
            auto.on_measurement(&cadence(85.0), now + 2 * SECOND),
            Some(Command::Resume)
        );
        assert_eq!(
            auto.on_measurement(&cadence(85.0), now + 3 * SECOND),
            None,
            "once"
        );
        auto.on_phase(Phase::Running);
        assert!(!auto.waits_for_pedalling());
    }

    #[test]
    fn a_rider_pedalling_at_the_start_is_left_alone() {
        let mut auto = AutoPause::default();
        let now = Instant::now();

        assert_eq!(auto.on_measurement(&cadence(90.0), now), None);
        assert_eq!(auto.on_measurement(&cadence(90.0), now + SECOND), None);
    }

    #[test]
    fn it_pauses_after_the_rider_stopped_for_a_while_and_resumes_when_they_pedal() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);

        assert_eq!(auto.on_measurement(&cadence(0.0), now + SECOND), None);
        assert_eq!(auto.on_measurement(&cadence(0.0), now + 2 * SECOND), None);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + STOPPED_AFTER),
            Some(Command::Pause)
        );
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + 4 * SECOND),
            None,
            "once"
        );
        auto.on_phase(Phase::Paused);

        assert_eq!(
            auto.on_measurement(&cadence(70.0), now + 10 * SECOND),
            Some(Command::Resume)
        );
        auto.on_phase(Phase::Running);
        assert_eq!(auto.on_measurement(&cadence(0.0), now + 11 * SECOND), None);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + 10 * SECOND + STOPPED_AFTER),
            Some(Command::Pause)
        );
    }

    #[test]
    fn a_pause_of_the_riders_is_not_resumed() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);

        auto.on_phase(Phase::Paused);

        assert!(!auto.waits_for_pedalling());
        assert_eq!(auto.on_measurement(&cadence(90.0), now + SECOND), None);
    }

    #[test]
    fn a_resume_of_the_riders_without_pedalling_stays_until_they_have_pedalled() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(0.0), now);
        auto.on_phase(Phase::Paused);

        // Resume pressed: the trainer's cadence never shows the pedalling.
        auto.on_phase(Phase::Running);

        assert_eq!(auto.on_measurement(&cadence(0.0), now + SECOND), None);
        assert_eq!(auto.on_measurement(&cadence(0.0), now + 60 * SECOND), None);
        auto.on_measurement(&cadence(80.0), now + 61 * SECOND);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + 61 * SECOND + STOPPED_AFTER),
            Some(Command::Pause)
        );
    }

    #[test]
    fn the_power_counts_when_the_trainer_sends_no_cadence() {
        let mut auto = AutoPause::default();
        let now = Instant::now();

        assert_eq!(auto.on_measurement(&power(0), now), Some(Command::Pause));
        auto.on_phase(Phase::Paused);
        assert_eq!(
            auto.on_measurement(&power(120), now + SECOND),
            Some(Command::Resume)
        );
    }

    #[test]
    fn measurements_without_cadence_or_power_and_heart_rates_change_nothing() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        let nothing = Measurement::Trainer(TrainerMeasurement::default());

        assert_eq!(auto.on_measurement(&nothing, now), None);
        assert_eq!(
            auto.on_measurement(&Measurement::HeartRate(Some(120)), now),
            None
        );
    }

    #[test]
    fn a_slow_crank_is_not_pedalling() {
        let mut auto = AutoPause::default();

        assert_eq!(
            auto.on_measurement(&cadence(5.0), Instant::now()),
            Some(Command::Pause)
        );
    }

    #[test]
    fn nothing_happens_once_the_workout_ended() {
        let mut auto = AutoPause::default();
        auto.on_phase(Phase::Finished);

        assert_eq!(auto.on_measurement(&cadence(0.0), Instant::now()), None);
    }

    fn cadence(rpm: f32) -> Measurement {
        Measurement::Trainer(TrainerMeasurement {
            cadence_rpm: Some(rpm),
            power_w: Some(100),
            ..TrainerMeasurement::default()
        })
    }

    fn power(watts: i16) -> Measurement {
        Measurement::Trainer(TrainerMeasurement {
            power_w: Some(watts),
            ..TrainerMeasurement::default()
        })
    }
}
