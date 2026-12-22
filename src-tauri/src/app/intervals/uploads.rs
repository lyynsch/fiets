//! Uploading the queued rides to intervals.icu as FIT files, each once, and then how hard the
//! rider found them.

use std::time::Duration;

use fiets_intervals::api::{ActivityUpload, EventId, IntervalsApi};
use fiets_intervals::error::IntervalsError;
use fiets_store::intervals::IntervalsLinks;
use fiets_store::workout_history::PerceivedEffort;
use fiets_workout::fit::encode_activity;

use super::SyncError;

const LOGGER_TARGET: &str = "Uploads";

/** Rides uploaded in one go; the rest wait for the next */
const BATCH: u32 = 5;
const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(6 * 60 * 60);
/** The name of a ride whose workout was deleted */
const UNNAMED_RIDE: &str = "Fiets ride";

/**
 * Queues the rides since Fiets was connected and uploads those due at `now` (unix ms). A ride
 * intervals.icu refuses is marked failed until the rider asks again; one that fails for now
 * waits longer each time (1 min, doubling up to 6 h). Stops at the first error that would
 * fail the others too (the network, a rate limit, access) and returns it. Returns whether a
 * ride was queued or its upload changed.
 */
pub async fn upload_due(
    api: &dyn IntervalsApi,
    links: &IntervalsLinks,
    now: i64,
) -> Result<bool, SyncError> {
    let mut changed = links.queue_new_rides(now).await? > 0;
    for due in links.due_uploads(now, BATCH).await? {
        let record = match due.record {
            Ok(record) => record,
            Err(e) => {
                links.set_upload_failed(due.id, e, None).await?;
                changed = true;
                continue;
            }
        };
        let upload = ActivityUpload {
            fit: encode_activity(&record),
            name: due.workout_name.unwrap_or_else(|| UNNAMED_RIDE.to_owned()),
            external_id: due.recording_id,
            paired_event: due.event_id.map(EventId),
        };
        match api.upload_activity(&upload).await {
            Ok(uploaded) => {
                log::info!(target: LOGGER_TARGET, "Uploaded ride {} as {:?}", due.id.0, uploaded.activity_id);
                links.set_uploaded(due.id, uploaded.activity_id).await?;
                changed = true;
            }
            Err(e @ (IntervalsError::Unauthorized | IntervalsError::Forbidden(_))) => {
                return Err(e.into());
            }
            Err(e) if e.is_transient() => {
                let retry_at = now.saturating_add(retry_delay(due.attempts, &e));
                links
                    .set_upload_failed(due.id, e.to_string(), Some(retry_at))
                    .await?;
                return Err(e.into());
            }
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "intervals.icu refused ride {}: {e}", due.id.0);
                links
                    .set_upload_failed(due.id, e.to_string(), None)
                    .await?;
                changed = true;
            }
        }
    }
    Ok(changed)
}

/**
 * Sends the perceived effort of the uploaded rides whose activity doesn't have it yet, as the
 * activity's RPE. A rating intervals.icu refuses (the activity was deleted there) isn't sent
 * again until the rider changes it; one that fails for now is tried at the next round. Stops at
 * the first error that would fail the others too and returns it.
 */
pub async fn send_efforts(api: &dyn IntervalsApi, links: &IntervalsLinks) -> Result<(), SyncError> {
    for due in links.due_efforts(BATCH).await? {
        let sent = api.set_activity_rpe(&due.activity_id, rpe(due.effort));
        match sent.await {
            Ok(()) => {
                log::info!(target: LOGGER_TARGET, "Sent ride {}'s effort, {:?}", due.id.0, due.effort);
            }
            Err(e @ (IntervalsError::Unauthorized | IntervalsError::Forbidden(_))) => {
                return Err(e.into());
            }
            Err(e) if e.is_transient() => return Err(e.into()),
            Err(e) => {
                log::warn!(target: LOGGER_TARGET, "intervals.icu refused ride {}'s effort: {e}", due.id.0);
            }
        }
        links.set_effort_sent(due.id, due.effort).await?;
    }
    Ok(())
}

/** A perceived effort on intervals.icu's RPE scale, at the step its own label names */
fn rpe(effort: PerceivedEffort) -> u8 {
    match effort {
        PerceivedEffort::Easy => 2,
        PerceivedEffort::Moderate => 3,
        PerceivedEffort::Hard => 5,
        PerceivedEffort::VeryHard => 7,
    }
}

/** ms until the next attempt after `attempts` failed ones; a rate limit's own wait if longer */
fn retry_delay(attempts: u32, error: &IntervalsError) -> i64 {
    let backoff = FIRST_RETRY
        .saturating_mul(2_u32.saturating_pow(attempts.min(16)))
        .min(LAST_RETRY);
    let delay = match error {
        IntervalsError::RateLimited {
            retry_after: Some(wait),
        } => backoff.max(*wait),
        _ => backoff,
    };
    i64::try_from(delay.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use fiets_intervals::testing::FakeIntervals;
    use fiets_store::workout_history::UploadStatus;
    use fiets_store::Store;
    use fiets_workout::record::{RecordBuilder, RecordEnd, RecordingStart};
    use fiets_workout::recorder::{JournalHeader, RecordingId, RecordingJournal as _};
    use fiets_workout::workout_parser::Workout;

    use super::*;

    #[test]
    fn retries_wait_longer_each_time_up_to_six_hours() {
        let network = IntervalsError::Network("offline".into());

        assert_eq!(retry_delay(0, &network), 60_000);
        assert_eq!(retry_delay(1, &network), 120_000);
        assert_eq!(retry_delay(30, &network), 6 * 3_600_000);
        let slow_down = IntervalsError::RateLimited {
            retry_after: Some(Duration::from_secs(900)),
        };
        assert_eq!(retry_delay(0, &slow_down), 900_000);
    }

    #[tokio::test]
    async fn a_ride_since_connecting_is_uploaded_once_with_its_plans_event() {
        let (_dir, store, fake) = setup();
        store.intervals.connect("i1", None).await.unwrap();
        let ride = ride(&store).await;

        assert!(upload_due(&fake, &store.intervals, now()).await.unwrap());
        assert!(!upload_due(&fake, &store.intervals, now()).await.unwrap());

        let uploads = fake.uploads();
        assert_eq!(uploads.len(), 1);
        assert_eq!(uploads[0].external_id, ride.recording_id.as_str());
        assert_eq!(uploads[0].name, UNNAMED_RIDE);
        assert_eq!(&uploads[0].fit[8..12], b".FIT");
        let entry = &store.history.list().await.unwrap()[0];
        let upload = entry.upload.as_ref().unwrap();
        assert_eq!(upload.status, UploadStatus::Uploaded);
        assert_eq!(upload.activity_id.as_deref(), Some("i1"));
    }

    #[tokio::test]
    async fn a_network_failure_tries_again_later_and_a_refusal_waits_for_the_rider() {
        let (_dir, store, fake) = setup();
        store.intervals.connect("i1", None).await.unwrap();
        ride(&store).await;

        fake.fail_next(IntervalsError::Network("offline".into()));
        assert!(upload_due(&fake, &store.intervals, now()).await.is_err());
        assert_eq!(status(&store).await, UploadStatus::Pending);
        assert!(
            !upload_due(&fake, &store.intervals, now()).await.unwrap(),
            "not due yet"
        );

        fake.fail_next(IntervalsError::Http {
            status: 422,
            message: "Bad file".into(),
        });
        upload_due(&fake, &store.intervals, now() + 120_000).await.unwrap();
        assert_eq!(status(&store).await, UploadStatus::Failed);
        assert!(fake.uploads().is_empty());
    }

    #[tokio::test]
    async fn a_rating_is_sent_once_the_ride_is_uploaded_and_again_when_it_changes() {
        let (_dir, store, fake) = setup();
        store.intervals.connect("i1", None).await.unwrap();
        ride(&store).await;
        let id = store.history.list().await.unwrap()[0].id;
        let rate = |effort| {
            let history = store.history.clone();
            async move {
                history
                    .set_perceived_effort(id, Some(effort))
                    .await
                    .unwrap()
            }
        };
        rate(PerceivedEffort::Hard).await;

        send_efforts(&fake, &store.intervals).await.unwrap();
        assert!(fake.rpes().is_empty(), "not uploaded yet");
        upload_due(&fake, &store.intervals, now()).await.unwrap();
        send_efforts(&fake, &store.intervals).await.unwrap();
        send_efforts(&fake, &store.intervals).await.unwrap();
        rate(PerceivedEffort::VeryHard).await;
        send_efforts(&fake, &store.intervals).await.unwrap();

        assert_eq!(fake.rpes(), [("i1".to_owned(), 5), ("i1".to_owned(), 7)]);
    }

    #[tokio::test]
    async fn a_rating_that_fails_for_now_is_sent_again_and_a_refused_one_is_not() {
        let (_dir, store, fake) = setup();
        store.intervals.connect("i1", None).await.unwrap();
        ride(&store).await;
        upload_due(&fake, &store.intervals, now()).await.unwrap();
        let id = store.history.list().await.unwrap()[0].id;
        store
            .history
            .set_perceived_effort(id, Some(PerceivedEffort::Easy))
            .await
            .unwrap();

        fake.fail_next(IntervalsError::Network("offline".into()));
        assert!(send_efforts(&fake, &store.intervals).await.is_err());
        fake.fail_next(IntervalsError::Http {
            status: 404,
            message: "Activity not found".into(),
        });
        send_efforts(&fake, &store.intervals).await.unwrap();
        send_efforts(&fake, &store.intervals).await.unwrap();

        let calls = fake.calls();
        assert_eq!(
            calls.iter().filter(|call| call.starts_with("rpe")).count(),
            2,
            "tried again after the network failed, not after the refusal"
        );
    }

    #[test]
    fn the_efforts_are_on_intervals_icu_s_scale_in_order() {
        let rpes = [
            PerceivedEffort::Easy,
            PerceivedEffort::Moderate,
            PerceivedEffort::Hard,
            PerceivedEffort::VeryHard,
        ]
        .map(rpe);

        assert_eq!(rpes, [2, 3, 5, 7]);
    }

    fn setup() -> (tempfile::TempDir, Store, FakeIntervals) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("fiets.db"), std::sync::Arc::new(|_| {}));
        (dir, store, FakeIntervals::default())
    }

    fn now() -> i64 {
        chrono::Utc::now().timestamp_millis()
    }

    async fn ride(store: &Store) -> JournalHeader {
        let header = JournalHeader {
            recording_id: RecordingId::random(),
            library_id: None,
            planned_id: None,
            workout_name: "Ride".into(),
            started_at: now(),
        };
        let record = RecordBuilder::new(RecordingStart {
            workout: Workout {
                name: "Ride".into(),
                blocks: vec![],
                cues: vec![],
            },
            ftp_w: 250,
            started_at: header.started_at,
        })
        .finish(RecordEnd::Finished, 60_000);
        store.journal.begin(&header).await.unwrap();
        store
            .journal
            .finish(&header.recording_id, &record)
            .await
            .unwrap();
        header
    }

    async fn status(store: &Store) -> UploadStatus {
        store.history.list().await.unwrap()[0]
            .upload
            .as_ref()
            .unwrap()
            .status
    }
}
