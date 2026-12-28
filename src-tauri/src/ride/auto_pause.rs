use std::time::Duration;

use fiets_workout::record::{Measurement, TrainerMeasurement};
use fiets_workout::runner::{Command, Phase, WorkoutStatus};
use fiets_workout::target::Target;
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
 * How long a command of this may take to show in the workout's phase. One that doesn't by then
 * was dropped (the runner was busy) or undone at once, and no longer holds this back.
 */
const COMMAND_SHOWS_WITHIN: Duration = Duration::from_secs(2);

/**
 * How long after the first measurement the workout waits for pedalling before it pauses for
 * the start. Many trainers send 0 rpm until they have timed two crank turns, so a rider
 * already pedalling at the start would otherwise be paused and resumed at once.
 */
pub const START_GRACE: Duration = Duration::from_secs(2);

/**
 * Starts the workout once the rider pedals and pauses it while they don't, from the trainer's
 * measurements. The workout starts running; without pedalling for `START_GRACE` from the first
 * measurement, it pauses until they start. Later, it pauses after `STOPPED_AFTER` without pedalling and resumes as
 * soon as they pedal again. In a rest (`is_rest`) it doesn't pause: the rider may stop there, and
 * has `STOPPED_AFTER` from its end to pedal again. The start still waits for pedalling.
 *
 * Only its own pauses are resumed: a pause of the rider's (in the app or on the trainer, which
 * `on_rider_command` hears of) stays until they resume, also one that came together with one of
 * this. A resume of the rider's while they don't pedal (a trainer whose cadence and power never
 * show it) isn't undone either: nothing pauses until they have pedalled again. Without
 * measurements nothing happens, so a trainer that sends neither runs as before.
 *
 * Nothing here waits on the phase alone: a command that never shows in it (dropped, or the
 * phase watch merged it with the rider's) stops counting after `COMMAND_SHOWS_WITHIN`.
 */
#[derive(Debug)]
pub struct AutoPause {
    /** The phase seen last */
    phase: Phase,
    /** The workout is paused by this: seen paused after a pause of this */
    paused_by_us: bool,
    /** A command of this on its way, and when it was sent */
    sent: Option<(Command, Instant)>,
    /** A command of the rider's on its way: nothing is sent until it shows or this passes */
    rider_until: Option<Instant>,
    /** No pedalling yet since the start: pauses `START_GRACE` after the first measurement */
    waiting_to_start: bool,
    /** When the first measurement with a cadence or power came */
    first_measurement: Option<Instant>,
    /** The last measurement with pedalling since the workout last ran again */
    last_pedalling: Option<Instant>,
    /** The workout is in a rest, where not pedalling is part of it */
    resting: bool,
}

impl Default for AutoPause {
    fn default() -> AutoPause {
        AutoPause {
            phase: Phase::Running,
            paused_by_us: false,
            sent: None,
            rider_until: None,
            waiting_to_start: true,
            first_measurement: None,
            last_pedalling: None,
            resting: false,
        }
    }
}

impl AutoPause {
    /**
     * Takes in a new phase of the workout's.
     */
    pub fn on_phase(&mut self, phase: Phase) {
        let sent = self.sent.as_ref().map(|(command, _)| command);
        match phase {
            Phase::Paused if self.phase != Phase::Paused => {
                self.paused_by_us = matches!(sent, Some(Command::Pause));
                self.sent = None;
                self.rider_until = None;
            }
            Phase::Running if self.phase == Phase::Paused => {
                if !matches!(sent, Some(Command::Resume)) {
                    // Resumed by the rider: leave them be until they pedal.
                    self.left_alone();
                }
                self.paused_by_us = false;
                self.sent = None;
                self.rider_until = None;
            }
            _ => {}
        }
        self.phase = phase;
    }

    /**
     * Takes in whether the workout is in a rest at `now`.
     */
    pub fn on_rest(&mut self, resting: bool, now: Instant) {
        if self.resting && !resting && self.last_pedalling.is_some() {
            // Not pedalling counts from the rest's end.
            self.last_pedalling = Some(now);
        }
        self.resting = resting;
    }

    /**
     * Takes in a pause or resume of the rider's at `now`, before it goes to the workout. It
     * wins over a command of this on its way.
     */
    pub fn on_rider_command(&mut self, command: &Command, now: Instant) {
        match command {
            Command::Pause => {
                self.paused_by_us = false;
            }
            Command::Resume => {
                self.left_alone();
            }
            _ => return,
        }
        self.sent = None;
        self.rider_until = Some(now + COMMAND_SHOWS_WITHIN);
    }

    /**
     * Takes in a measurement at `now`: the command to send for it, if any.
     */
    pub fn on_measurement(&mut self, measurement: &Measurement, now: Instant) -> Option<Command> {
        let Measurement::Trainer(trainer) = measurement else {
            return None;
        };
        let pedalling = is_pedalling(trainer)?;
        self.first_measurement.get_or_insert(now);
        if pedalling && self.phase == Phase::Running {
            self.waiting_to_start = false;
            self.last_pedalling = Some(now);
        }
        if self.waiting_for_a_command(now) {
            return None;
        }
        let command = match self.phase {
            Phase::Paused if pedalling && self.paused_by_us => {
                self.waiting_to_start = false;
                self.last_pedalling = Some(now);
                Command::Resume
            }
            Phase::Running if !pedalling && self.stopped_pedalling(now) => Command::Pause,
            _ => return None,
        };
        self.sent = Some((command, now));
        Some(command)
    }

    /**
     * Whether the workout is paused until the rider pedals.
     */
    pub fn waits_for_pedalling(&self) -> bool {
        self.phase == Phase::Paused && self.paused_by_us
    }

    /**
     * Whether the workout is paused until the rider pedals for the first time.
     */
    pub fn waits_to_start(&self) -> bool {
        self.waits_for_pedalling() && self.waiting_to_start
    }

    /** Nothing pauses until the rider has pedalled. */
    fn left_alone(&mut self) {
        self.waiting_to_start = false;
        self.last_pedalling = None;
    }

    /**
     * Whether a command, this one's or the rider's, is still on its way at `now`. One that took
     * longer than `COMMAND_SHOWS_WITHIN` is forgotten.
     */
    fn waiting_for_a_command(&mut self, now: Instant) -> bool {
        if self
            .sent
            .as_ref()
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) >= COMMAND_SHOWS_WITHIN)
        {
            self.sent = None;
        }
        if self.rider_until.is_some_and(|until| now >= until) {
            self.rider_until = None;
        }
        self.sent.is_some() || self.rider_until.is_some()
    }

    fn stopped_pedalling(&self, now: Instant) -> bool {
        match self.last_pedalling {
            Some(last) => !self.resting && now.saturating_duration_since(last) >= STOPPED_AFTER,
            None => {
                self.waiting_to_start
                    && self
                        .first_measurement
                        .is_some_and(|first| now.saturating_duration_since(first) >= START_GRACE)
            }
        }
    }
}

/**
 * Whether the workout asks for no power now: a step at 0 W, also one ridden with ERG off. A free
 * ride is none, as the rider rides there.
 */
pub fn is_rest(status: &WorkoutStatus) -> bool {
    match status.erg_off {
        Some(erg_off) => erg_off.planned_power == 0,
        None => status.target == Some(Target::Power(0)),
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
        let now = not_pedalling_since_the_start(&mut auto, &cadence(0.0));

        assert_eq!(
            auto.on_measurement(&cadence(0.0), now),
            Some(Command::Pause)
        );
        auto.on_phase(Phase::Paused);
        assert!(auto.waits_for_pedalling());
        assert!(auto.waits_to_start());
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
    fn the_start_waits_for_the_trainers_first_cadence() {
        let mut auto = AutoPause::default();
        let now = Instant::now();

        // Trainers send 0 rpm until they have timed two crank turns.
        assert_eq!(auto.on_measurement(&cadence(0.0), now), None);
        assert_eq!(auto.on_measurement(&cadence(0.0), now + SECOND), None);
        assert_eq!(
            auto.on_measurement(&cadence(90.0), now + 3 * SECOND / 2),
            None
        );
        assert_eq!(auto.on_measurement(&cadence(90.0), now + START_GRACE), None);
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
    fn a_rest_without_pedalling_runs_on_and_the_time_to_pedal_counts_from_its_end() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);
        auto.on_rest(true, now + SECOND);

        assert_eq!(auto.on_measurement(&cadence(0.0), now + 2 * SECOND), None);
        assert_eq!(auto.on_measurement(&cadence(0.0), now + 60 * SECOND), None);

        let end = now + 61 * SECOND;
        auto.on_rest(false, end);
        assert_eq!(auto.on_measurement(&cadence(0.0), end + 2 * SECOND), None);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), end + STOPPED_AFTER),
            Some(Command::Pause)
        );
    }

    #[test]
    fn a_workout_that_begins_with_a_rest_still_waits_for_the_start() {
        let mut auto = AutoPause::default();
        auto.on_rest(true, Instant::now());
        let now = not_pedalling_since_the_start(&mut auto, &cadence(0.0));

        assert_eq!(
            auto.on_measurement(&cadence(0.0), now),
            Some(Command::Pause)
        );
    }

    #[test]
    fn a_rests_end_doesnt_pause_a_rider_who_resumed_without_pedalling() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);
        auto.on_rider_command(&Command::Resume, now);
        auto.on_rest(true, now);
        auto.on_rest(false, now + 10 * SECOND);

        assert_eq!(auto.on_measurement(&cadence(0.0), now + 60 * SECOND), None);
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
        let now = not_pedalling_since_the_start(&mut auto, &cadence(0.0));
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
    fn a_later_pause_is_no_longer_the_start() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);

        auto.on_measurement(&cadence(0.0), now + STOPPED_AFTER);
        auto.on_phase(Phase::Paused);

        assert!(auto.waits_for_pedalling());
        assert!(!auto.waits_to_start());
    }

    #[test]
    fn a_pause_the_runner_dropped_is_sent_again() {
        let mut auto = AutoPause::default();
        let now = not_pedalling_since_the_start(&mut auto, &cadence(0.0));

        assert_eq!(
            auto.on_measurement(&cadence(0.0), now),
            Some(Command::Pause)
        );
        // Still running: the pause never arrived.
        assert_eq!(auto.on_measurement(&cadence(0.0), now + SECOND), None);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + COMMAND_SHOWS_WITHIN),
            Some(Command::Pause)
        );
    }

    #[test]
    fn a_resume_the_runner_dropped_is_sent_again() {
        let mut auto = AutoPause::default();
        let now = not_pedalling_since_the_start(&mut auto, &cadence(0.0));
        auto.on_measurement(&cadence(0.0), now);
        auto.on_phase(Phase::Paused);

        assert_eq!(
            auto.on_measurement(&cadence(90.0), now + SECOND),
            Some(Command::Resume)
        );
        assert!(auto.waits_for_pedalling(), "until it shows");
        assert_eq!(
            auto.on_measurement(&cadence(90.0), now + SECOND + COMMAND_SHOWS_WITHIN),
            Some(Command::Resume)
        );
    }

    #[test]
    fn a_riders_pause_together_with_ours_is_not_resumed() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + STOPPED_AFTER),
            Some(Command::Pause)
        );

        auto.on_rider_command(&Command::Pause, now + STOPPED_AFTER);
        auto.on_phase(Phase::Paused);

        assert!(!auto.waits_for_pedalling());
        assert_eq!(auto.on_measurement(&cadence(90.0), now + 5 * SECOND), None);
        assert_eq!(auto.on_measurement(&cadence(90.0), now + 30 * SECOND), None);
    }

    #[test]
    fn nothing_is_sent_while_a_riders_pause_is_on_its_way() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);

        auto.on_rider_command(&Command::Pause, now + STOPPED_AFTER);

        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + STOPPED_AFTER),
            None
        );
        auto.on_phase(Phase::Paused);
        assert!(!auto.waits_for_pedalling());
    }

    #[test]
    fn a_riders_resume_the_phase_never_showed_doesnt_stop_the_pauses() {
        let mut auto = AutoPause::default();
        let now = Instant::now();
        auto.on_measurement(&cadence(90.0), now);
        auto.on_measurement(&cadence(0.0), now + STOPPED_AFTER);

        // The rider resumed at once: the phase watch shows only Running.
        auto.on_rider_command(&Command::Resume, now + 4 * SECOND);
        auto.on_phase(Phase::Running);

        assert_eq!(auto.on_measurement(&cadence(0.0), now + 10 * SECOND), None);
        auto.on_measurement(&cadence(90.0), now + 11 * SECOND);
        assert_eq!(
            auto.on_measurement(&cadence(0.0), now + 11 * SECOND + STOPPED_AFTER),
            Some(Command::Pause)
        );
    }

    #[test]
    fn the_power_counts_when_the_trainer_sends_no_cadence() {
        let mut auto = AutoPause::default();
        let now = not_pedalling_since_the_start(&mut auto, &power(0));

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
        let now = not_pedalling_since_the_start(&mut auto, &cadence(5.0));

        assert_eq!(
            auto.on_measurement(&cadence(5.0), now),
            Some(Command::Pause)
        );
    }

    #[test]
    fn nothing_happens_once_the_workout_ended() {
        let mut auto = AutoPause::default();
        auto.on_phase(Phase::Finished);

        assert_eq!(auto.on_measurement(&cadence(0.0), Instant::now()), None);
    }

    /**
     * Gives `auto` its first measurement, `not_pedalling`, and the time `START_GRACE` later,
     * when the next one without pedalling pauses for the start.
     */
    fn not_pedalling_since_the_start(auto: &mut AutoPause, not_pedalling: &Measurement) -> Instant {
        let start = Instant::now();
        assert_eq!(auto.on_measurement(not_pedalling, start), None, "not yet");
        assert_eq!(
            auto.on_measurement(not_pedalling, start + START_GRACE / 2),
            None,
            "not yet"
        );
        start + START_GRACE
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
