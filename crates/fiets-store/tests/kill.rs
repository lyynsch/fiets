//! A recording survives the app being killed: a child process records into a database and is
//! killed with SIGKILL, then the database is opened again and the recording recovered. At most
//! the last flush interval (1 s) is lost.

#![cfg(unix)]

// A module, so the workspace's clippy settings allow unwrap here as in the unit tests.
#[cfg(test)]
mod kill {
    use std::io::{BufRead, BufReader};
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use tokio::sync::{broadcast, mpsc};
    use fiets_store::Store;
    use fiets_workout::record::{Measurement, RecordEnd, RecordingStart, TrainerMeasurement};
    use fiets_workout::recorder::{RecorderInputs, RecordingId, RecordingLinks, WorkoutRecorder};
    use fiets_workout::workout_parser::{Block, Workout};

    /** Set in the child: where to record */
    const CHILD_DATABASE: &str = "FIETS_KILL_TEST_DATABASE";
    const RECORDING_LINE: &str = "RECORDING ";
    /** How long the child records before it is killed */
    const RECORD_FOR: Duration = Duration::from_secs(3);
    /** The flush interval, plus some time for the commit and for the child to be scheduled */
    const MAY_LOSE_MS: i64 = 1_000 + 500;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_recording_survives_a_kill() {
        match std::env::var(CHILD_DATABASE) {
            Ok(path) => record_until_killed(Path::new(&path)).await,
            Err(_) => kill_a_recording_child_and_recover().await,
        }
    }

    async fn kill_a_recording_child_and_recover() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fiets.db");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "kill::a_recording_survives_a_kill",
                "--exact",
                "--nocapture",
            ])
            .env(CHILD_DATABASE, &path)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        let recording_id = stdout
            .lines()
            .map_while(Result::ok)
            .find_map(|line| line.strip_prefix(RECORDING_LINE).map(str::to_owned))
            .expect("the child says what it records");

        std::thread::sleep(RECORD_FOR);
        child.kill().unwrap(); // SIGKILL
        let killed_at = unix_ms();
        child.wait().unwrap();

        let store = Store::open(path, Arc::new(|_| {}));
        let recovery = store.recovery.recover().await.unwrap();
        assert_eq!(recovery.recovered.len(), 1, "failed: {:?}", recovery.failed);
        let found = store
            .history
            .find(&RecordingId::from_stored(recording_id))
            .await
            .unwrap()
            .expect("the recovered workout");
        let record = found.record;
        assert_eq!(record.end, RecordEnd::Recovered);
        let power = &record.recording.series.power_w;
        assert!(power.len() >= 20, "{} measurements", power.len());
        let last_saved_at = record.recording.started_at + record.elapsed_ms as i64;
        let lost_ms = killed_at - last_saved_at;
        assert!(lost_ms <= MAY_LOSE_MS, "lost {lost_ms} ms");
    }

    /** The child: records a measurement every 100 ms until it is killed. */
    async fn record_until_killed(path: &Path) {
        let store = Store::open(path.to_path_buf(), Arc::new(|_| {}));
        let (_workout_events, workout_events_rx) = mpsc::unbounded_channel();
        let (measurements, measurements_rx) = broadcast::channel(64);
        let start = RecordingStart {
            workout: Workout {
                name: "Until killed".into(),
                blocks: vec![Block::FreeRide {
                    duration_ms: 3_600_000,
                    cadence: None,
                }],
                cues: vec![],
            },
            ftp_w: 250,
            started_at: unix_ms(),
        };
        let recorder = WorkoutRecorder::start(
            Arc::new(store.journal.clone()),
            start,
            RecordingLinks::default(),
            RecorderInputs {
                workout_events: workout_events_rx,
                measurements: measurements_rx,
                live_updates: None,
            },
            Arc::new(|e| eprintln!("journal error: {e}")),
        );
        println!("{RECORDING_LINE}{}", recorder.recording_id().as_str());

        for watts in 0.. {
            let measurement = Measurement::Trainer(TrainerMeasurement {
                power_w: Some(watts % 400),
                ..TrainerMeasurement::default()
            });
            let _ = measurements.send(measurement);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn unix_ms() -> i64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        i64::try_from(since.as_millis()).unwrap()
    }
}
