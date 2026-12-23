//! Keeps the screen on while a workout runs or is paused, so the ride screen stays readable from
//! the saddle without touching the computer or the phone.

use std::sync::Arc;

use fiets_workout::runner::Phase;
use thiserror::Error;
use tokio::sync::watch;

use crate::ride::workout::WorkoutProgress;

const LOGGER_TARGET: &str = "Screen";

#[derive(Debug, Error)]
#[error("Could not keep the screen on: {0}")]
pub struct ScreenError(pub String);

/**
 * The platform's way of keeping the display on. Its calls may block (D-Bus, JNI), so
 * [`keep_screen_on_while_riding`] makes them on tokio's blocking threads.
 */
pub trait ScreenAwake: Send + Sync + 'static {
    /** Keeps the display on, and the system awake, until `allow_off`. */
    fn keep_on(&self) -> Result<(), ScreenError>;
    /** Lets the display go off again as the system's settings say. */
    fn allow_off(&self) -> Result<(), ScreenError>;
}

/**
 * Keeps the screen on from a workout's start until it finishes or stops, pauses included,
 * following `progress` until its sender is gone. A failure is logged and not tried again
 * before the next workout: the ride goes on, the screen just may go off.
 */
pub async fn keep_screen_on_while_riding(
    mut progress: watch::Receiver<Option<WorkoutProgress>>,
    screen: Arc<dyn ScreenAwake>,
) {
    let mut kept_on = false;
    loop {
        let riding = is_riding(progress.borrow_and_update().as_ref());
        if riding != kept_on {
            switch(&screen, riding).await;
            kept_on = riding;
        }
        if progress.changed().await.is_err() {
            break;
        }
    }
    if kept_on {
        switch(&screen, false).await;
    }
}

/**
 * Supported on desktop (Linux through the D-Bus ScreenSaver and logind, macOS and Windows
 * through their power APIs) by the `keepawake` crate.
 */
#[cfg(desktop)]
#[derive(Default)]
pub struct DesktopScreen {
    awake: std::sync::Mutex<Option<keepawake::KeepAwake>>,
}

#[cfg(desktop)]
impl ScreenAwake for DesktopScreen {
    fn keep_on(&self) -> Result<(), ScreenError> {
        let awake = keepawake::Builder::default()
            .display(true)
            .idle(true)
            .reason("A workout is running")
            .app_name("Fiets")
            .app_reverse_domain("dev.fiets")
            .create()
            .map_err(|e| ScreenError(e.to_string()))?;
        *self.lock() = Some(awake);
        Ok(())
    }

    fn allow_off(&self) -> Result<(), ScreenError> {
        // Dropping it ends the inhibition.
        self.lock().take();
        Ok(())
    }
}

#[cfg(desktop)]
impl DesktopScreen {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<keepawake::KeepAwake>> {
        // Nothing can be left half done under this lock: take the value even after a panic.
        self.awake
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/** Whether a workout runs or is paused: the ride screen is up */
pub fn is_riding(progress: Option<&WorkoutProgress>) -> bool {
    progress.is_some_and(|p| matches!(p.phase, Phase::Running | Phase::Paused))
}

async fn switch(screen: &Arc<dyn ScreenAwake>, on: bool) {
    let screen = screen.clone();
    let switched = tokio::task::spawn_blocking(move || {
        if on {
            screen.keep_on()
        } else {
            screen.allow_off()
        }
    })
    .await
    .unwrap_or_else(|e| Err(ScreenError(e.to_string())));
    match switched {
        Ok(()) if on => log::info!(target: LOGGER_TARGET, "Keeping the screen on during the ride."),
        Ok(()) => log::info!(target: LOGGER_TARGET, "The screen may go off again."),
        Err(e) => log::warn!(target: LOGGER_TARGET, "{e}"),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use fiets_workout::intensity::Intensity;

    use super::*;

    #[tokio::test]
    async fn the_screen_stays_on_from_start_through_a_pause_until_the_workout_ends() {
        let (progress, receiver) = watch::channel(None);
        let screen = Arc::new(FakeScreen::default());
        let follow = tokio::spawn(keep_screen_on_while_riding(receiver, screen.clone()));

        for phase in [
            Phase::Running,
            Phase::Running,
            Phase::Paused,
            Phase::Running,
        ] {
            send(&progress, Some(phase)).await;
        }
        send(&progress, Some(Phase::Finished)).await;

        assert_eq!(screen.calls(), ["on", "off"]);
        drop(progress);
        follow.await.unwrap();
        assert_eq!(screen.calls(), ["on", "off"]);
    }

    #[tokio::test]
    async fn each_workout_keeps_it_on_again() {
        let (progress, receiver) = watch::channel(None);
        let screen = Arc::new(FakeScreen::default());
        let follow = tokio::spawn(keep_screen_on_while_riding(receiver, screen.clone()));

        for phase in [
            Some(Phase::Running),
            Some(Phase::Stopped),
            None,
            Some(Phase::Running),
        ] {
            send(&progress, phase).await;
        }

        assert_eq!(screen.calls(), ["on", "off", "on"]);
        drop(progress);
        follow.await.unwrap();
        assert_eq!(
            screen.calls(),
            ["on", "off", "on", "off"],
            "let go when nothing follows"
        );
    }

    #[tokio::test]
    async fn a_failure_isnt_tried_again_during_the_same_ride() {
        let (progress, receiver) = watch::channel(None);
        let screen = Arc::new(FakeScreen {
            fail: true,
            ..FakeScreen::default()
        });
        let follow = tokio::spawn(keep_screen_on_while_riding(receiver, screen.clone()));

        for phase in [Phase::Running, Phase::Running, Phase::Paused] {
            send(&progress, Some(phase)).await;
        }

        assert_eq!(screen.calls(), ["on"]);
        drop(progress);
        follow.await.unwrap();
    }

    #[derive(Default)]
    struct FakeScreen {
        fail: bool,
        calls: Mutex<Vec<&'static str>>,
    }

    impl FakeScreen {
        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl ScreenAwake for FakeScreen {
        fn keep_on(&self) -> Result<(), ScreenError> {
            self.calls.lock().unwrap().push("on");
            if self.fail {
                Err(ScreenError(String::from("no screensaver service")))
            } else {
                Ok(())
            }
        }

        fn allow_off(&self) -> Result<(), ScreenError> {
            self.calls.lock().unwrap().push("off");
            Ok(())
        }
    }

    /** Sends a progress in `phase` and lets the follower handle it. */
    async fn send(progress: &watch::Sender<Option<WorkoutProgress>>, phase: Option<Phase>) {
        progress.send_replace(phase.map(|phase| WorkoutProgress {
            phase,
            elapsed_ms: 0,
            total_ms: 60_000,
            target_power: None,
            target_resistance: None,
            target_cadence: None,
            cue: None,
            ftp: 250,
            intensity: Intensity::default(),
            step_offset: 0,
            erg_off: None,
            held: false,
            repeat_ms: 0,
            steps: None,
            waits_for_pedalling: false,
            waits_to_start: false,
        }));
        // The follower runs on this runtime: give it time to see the change and switch on a
        // blocking thread.
        for _ in 0..20 {
            tokio::task::yield_now().await;
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    }
}
