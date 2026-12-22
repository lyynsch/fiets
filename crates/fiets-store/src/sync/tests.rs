//! Two devices, each a database in a temp dir, edit offline and then merge each other's
//! changes: both must end with the same data, whatever order the files come in.

use fiets_workout::workout_parser::{Block, Workout};
use rusqlite::params;

use super::*;
use fiets_workout::record::RecordEnd;
use fiets_workout::recorder::{JournalHeader, RecordingJournal};

use crate::database::unix_ms_now;
use crate::error::StoreError;
use crate::test_support::{completed, events, finished, header_at, store};
use crate::user_profiles::{DateFormat, UserProfile, WeightUnit};
use crate::workout_history::PerceivedEffort;
use crate::workout_library::{RecipeLink, WorkoutId, WorkoutLabels};
use crate::Store;

// Real SQLite in a temp dir, in real time (see database.rs).

const FILE: &[u8] = b"<workout_file>sweet spot</workout_file>";

#[tokio::test]
async fn a_new_database_records_its_changes_from_the_start() {
    let (_dir, a) = store();

    let entry = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();

    let changes = a.sync.changes_since(0).await.unwrap();
    assert!(changes.up_to > 0);
    let workout_fields: Vec<&str> = changes
        .changes
        .iter()
        .filter(|c| c.entity == "workout")
        .map(|c| c.field.as_str())
        .collect();
    assert_eq!(
        workout_fields,
        [
            "",
            "blocks",
            "category",
            "cues",
            "imported_at",
            "name",
            "plan_only",
            "recipe"
        ]
    );
    let key = &changes.changes.first().unwrap().key;
    assert!(
        key.starts_with("file:"),
        "an imported file is known by its hash: {key}"
    );
    assert_eq!(a.library.list().await.unwrap(), [entry]);
}

#[tokio::test]
async fn the_other_device_gets_the_library_its_tags_the_plans_and_the_profile() {
    let ((_da, a), (_db, b)) = (store(), store());
    let created = a
        .library
        .create(&workout("Threshold", 1.0), &labels(&["Indoor", "base"]))
        .await
        .unwrap();
    a.plans
        .plan(created.id, 1_765_000_000_000, Some("after work"))
        .await
        .unwrap();
    a.profiles.save(&profile("Lyn", Some(250))).await.unwrap();

    let report = send(&a, &b).await;

    assert!(report.rows >= 5, "{report:?}");
    assert_eq!(report.skipped, 0);
    let library = b.library.list().await.unwrap();
    assert_eq!(library.len(), 1);
    assert_eq!(library[0].name, "Threshold");
    assert_eq!(library[0].labels.tags, ["base", "Indoor"]);
    let blocks = b.library.get(library[0].id).await.unwrap().blocks;
    assert_eq!(blocks, workout("Threshold", 1.0).blocks);
    let plans = b.plans.list(0, i64::MAX).await.unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].workout_id, Some(library[0].id));
    assert_eq!(plans[0].note.as_deref(), Some("after work"));
    assert_eq!(
        b.profiles.get().await.unwrap(),
        Some(profile("Lyn", Some(250)))
    );
}

#[tokio::test]
async fn a_merge_is_not_a_local_change_and_merging_again_changes_nothing() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    let before = b.sync.local_version().await.unwrap();

    send(&a, &b).await;
    let again = send(&a, &b).await;

    assert_eq!(again, MergeReport::default());
    assert_eq!(b.sync.local_version().await.unwrap(), before);
    assert_eq!(b.sync.changes_since(before).await.unwrap().changes, []);
}

#[tokio::test]
async fn offline_edits_of_different_fields_on_two_devices_both_stay() {
    let ((_da, a), (_db, b)) = (store(), store());
    let entry = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    a.profiles.save(&profile("Lyn", Some(250))).await.unwrap();
    send(&a, &b).await;
    let on_b = only_workout(&b).await;

    // Offline: the name on one, the blocks and the FTP on the other
    a.library.rename(entry.id, "Sweet spot 3x10").await.unwrap();
    b.library
        .update(
            on_b,
            &workout("Sweet spot", 0.92),
            &WorkoutLabels::default(),
        )
        .await
        .unwrap();
    b.profiles.save(&profile("Lyn", Some(260))).await.unwrap();
    exchange(&a, &b).await;

    for device in [&a, &b] {
        let id = only_workout(device).await;
        let stored = device.library.get(id).await.unwrap();
        // The rename and the new blocks; B's update wrote the old name, which A's rename beats
        // only by its version: both wrote it once since, so the greater site id decides.
        assert_eq!(stored.blocks, workout("Sweet spot", 0.92).blocks);
        assert_eq!(
            device.profiles.get().await.unwrap().unwrap().ftp_w,
            Some(260)
        );
    }
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn the_same_field_edited_on_both_ends_the_same_on_both() {
    let ((_da, a), (_db, b)) = (store(), store());
    let entry = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;

    a.library.rename(entry.id, "From A").await.unwrap();
    b.library
        .rename(only_workout(&b).await, "From B")
        .await
        .unwrap();
    // In opposite orders on the two devices
    let from_a = changes_of(&a).await;
    let from_b = changes_of(&b).await;
    b.sync.merge(from_a).await.unwrap();
    a.sync.merge(from_b).await.unwrap();

    assert_same(&a, &b).await;
    let name = a.library.list().await.unwrap()[0].name.clone();
    assert!(name == "From A" || name == "From B", "{name}");
}

#[tokio::test]
async fn a_delete_beats_an_edit_made_offline_on_another_device() {
    let ((_da, a), (_db, b)) = (store(), store());
    let entry = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;

    a.library.delete(entry.id).await.unwrap();
    b.library
        .rename(only_workout(&b).await, "Renamed")
        .await
        .unwrap();
    exchange(&a, &b).await;

    assert_eq!(a.library.list().await.unwrap(), []);
    assert_eq!(b.library.list().await.unwrap(), []);
}

#[tokio::test]
async fn a_removed_tag_goes_and_can_come_back() {
    let ((_da, a), (_db, b)) = (store(), store());
    let entry = a
        .library
        .create(&workout("Threshold", 1.0), &labels(&["indoor"]))
        .await
        .unwrap();
    send(&a, &b).await;

    let threshold = workout("Threshold", 1.0);
    a.library
        .update(entry.id, &threshold, &labels(&[]))
        .await
        .unwrap();
    send(&a, &b).await;
    assert_eq!(
        b.library.list().await.unwrap()[0].labels.tags,
        Vec::<String>::new()
    );

    a.library
        .update(entry.id, &threshold, &labels(&["Indoor"]))
        .await
        .unwrap();
    send(&a, &b).await;
    assert_eq!(b.library.list().await.unwrap()[0].labels.tags, ["Indoor"]);
}

#[tokio::test]
async fn the_same_file_imported_on_both_devices_is_one_workout() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    b.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();

    exchange(&a, &b).await;

    assert_eq!(a.library.list().await.unwrap().len(), 1);
    assert_eq!(b.library.list().await.unwrap().len(), 1);
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn a_synced_import_is_found_when_its_file_is_imported_again() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;

    b.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();

    assert_eq!(b.library.list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_plan_that_comes_before_its_workout_is_linked_once_the_workout_comes() {
    let ((_da, a), (_db, b)) = (store(), store());
    let entry = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    a.plans.plan(entry.id, 1_000, None).await.unwrap();
    let mut changes = changes_of(&a).await;
    // The plan's fields first, the workout's after, in two files
    let (workout, plan): (Vec<Change>, Vec<Change>) = changes
        .changes
        .drain(..)
        .partition(|c| c.entity == "workout");
    b.sync
        .merge(ChangeSet {
            changes: plan,
            ..changes.clone()
        })
        .await
        .unwrap();
    assert_eq!(b.plans.list(0, i64::MAX).await.unwrap().len(), 1);
    assert_eq!(b.plans.list(0, i64::MAX).await.unwrap()[0].workout_id, None);

    b.sync
        .merge(ChangeSet {
            changes: workout,
            ..changes
        })
        .await
        .unwrap();

    let plans = b.plans.list(0, i64::MAX).await.unwrap();
    assert_eq!(plans[0].workout_id, Some(only_workout(&b).await));
}

#[tokio::test]
async fn two_plans_of_the_same_intervals_event_become_one_on_both_devices() {
    let ((_da, a), (_db, b)) = (store(), store());
    let on_a = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;
    let on_b = only_workout(&b).await;
    let plan_a = a.plans.plan(on_a.id, 1_000, None).await.unwrap();
    let plan_b = b.plans.plan(on_b, 1_000, None).await.unwrap();
    link_event(&a, plan_a.id.0, 77).await;
    link_event(&b, plan_b.id.0, 77).await;

    exchange(&a, &b).await;
    // The delete a merge decided travels as a local change
    exchange(&a, &b).await;

    assert_eq!(a.plans.list(0, i64::MAX).await.unwrap().len(), 1);
    assert_eq!(b.plans.list(0, i64::MAX).await.unwrap().len(), 1);
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn a_snapshot_brings_a_new_device_up_to_date() {
    let ((_da, a), (_db, b), (_dc, c)) = (store(), store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;
    b.library
        .create(&workout("Threshold", 1.0), &WorkoutLabels::default())
        .await
        .unwrap();

    let snapshot = b.sync.snapshot().await.unwrap();
    c.sync
        .merge(ChangeSet {
            site: b.sync.site_id().await.unwrap(),
            seq: 4,
            kind: ChangeSetKind::Snapshot,
            created_at: 0,
            changes: snapshot.changes,
        })
        .await
        .unwrap();

    assert_eq!(c.library.list().await.unwrap().len(), 2);
    assert_eq!(c.sync.peers().await.unwrap()[0].applied_seq, 4);
}

#[tokio::test]
async fn a_row_a_newer_fiets_wrote_is_skipped_and_the_rest_merged() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    let mut set = changes_of(&a).await;
    for change in &mut set.changes {
        if change.field == "category" {
            change.value = Some(r#"["hill_climb"]"#.into());
        }
    }
    set.changes.push(Change {
        entity: "gear".into(),
        key: "g1".into(),
        field: String::new(),
        value: None,
        version: 1,
        site: set.site.clone(),
    });

    let report = b.sync.merge(set).await.unwrap();

    // The workout; the gear stays in the clock, for a Fiets that knows it
    assert_eq!(report.skipped, 1, "{report:?}");
    assert_eq!(b.library.list().await.unwrap(), []);
}

#[tokio::test]
async fn connecting_to_another_storage_starts_over() {
    let (_dir, a) = store();
    a.sync
        .connect(SyncProvider::GoogleDrive, Some("lyn"), None, "A")
        .await
        .unwrap();
    a.sync.uploaded(3, 10).await.unwrap();

    let same = a
        .sync
        .connect(SyncProvider::GoogleDrive, Some("lyn"), None, "A")
        .await
        .unwrap();
    assert_eq!((same.next_seq, same.exported_version), (4, 10));

    let other = a
        .sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "A")
        .await
        .unwrap();
    assert_eq!((other.next_seq, other.exported_version), (1, 0));
    assert_eq!(other.folder.as_deref(), Some("/sync"));

    a.sync.disconnect().await.unwrap();
    assert_eq!(a.sync.account().await.unwrap(), None);
}

#[tokio::test]
async fn the_latest_edit_wins_however_often_the_other_device_edited() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    send(&a, &b).await;
    let (on_a, on_b) = (only_workout(&a).await, only_workout(&b).await);

    for name in ["A one", "A two", "A three"] {
        a.library.rename(on_a, name).await.unwrap();
    }
    later().await;
    b.library.rename(on_b, "B, later").await.unwrap();
    exchange(&a, &b).await;

    assert_eq!(a.library.get(on_a).await.unwrap().entry.name, "B, later");
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn a_device_whose_clock_is_behind_still_edits_after_what_it_merged() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.profiles.save(&profile("Lyn", Some(250))).await.unwrap();
    let mut set = changes_of(&a).await;
    // A's clock runs a day ahead
    for change in &mut set.changes {
        if !change.field.is_empty() {
            change.version += 24 * 60 * 60 * 1000 * tables::HLC_PER_MS;
        }
    }
    b.sync.merge(set.clone()).await.unwrap();

    b.profiles.save(&profile("Lyn", Some(260))).await.unwrap();
    let back = changes_of(&b).await;
    let ftp = |set: &ChangeSet| {
        set.changes
            .iter()
            .find(|c| c.entity == "profile" && c.field == "ftp_w")
            .unwrap()
            .version
    };
    assert!(ftp(&back) > ftp(&set), "B's edit comes after A's");
}

#[tokio::test]
async fn a_ride_reaches_the_other_device_as_its_summary_and_its_rating_and_delete_come_back() {
    let ((_da, a), (_db, b)) = (store(), store());
    let workout = a
        .library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap()
        .id;
    let plan = a
        .plans
        .plan(workout, 1_765_000_000_000, None)
        .await
        .unwrap();
    let header = JournalHeader {
        library_id: Some(workout.0),
        planned_id: Some(plan.id.0),
        ..header_at(1_765_000_100_000)
    };
    let ride = completed(&a, header, RecordEnd::Finished).await;

    send(&a, &b).await;

    let rides = b.history.list().await.unwrap();
    assert_eq!(rides.len(), 1);
    let there = &rides[0];
    assert!(!there.recorded_here);
    assert_eq!(there.started_at, 1_765_000_100_000);
    assert_eq!(there.end, RecordEnd::Finished);
    assert_eq!(there.workout_name.as_deref(), Some("Sweet spot"));
    let b_plans = b.plans.list(0, i64::MAX).await.unwrap();
    assert_eq!(b_plans[0].rides.len(), 1, "the plan is done there too");
    assert!(matches!(
        b.history.get(there.id).await,
        Err(StoreError::RecordedElsewhere(_))
    ));
    assert!(matches!(
        b.intervals.request_upload(there.id).await,
        Err(StoreError::RecordedElsewhere(_))
    ));

    b.history
        .set_perceived_effort(there.id, Some(PerceivedEffort::Hard))
        .await
        .unwrap();
    send(&b, &a).await;
    let here = a.history.get(ride).await.unwrap();
    assert_eq!(here.perceived_effort, Some(PerceivedEffort::Hard));
    assert!(here.links.planned_workout_id.is_some(), "its links stay");

    b.history.delete(there.id).await.unwrap();
    send(&b, &a).await;
    assert_eq!(a.history.list().await.unwrap(), []);
}

#[tokio::test]
async fn a_ride_syncs_once_its_record_is_filed() {
    let (_da, a) = store();
    let header = header_at(1_765_000_100_000);
    a.journal.begin(&header).await.unwrap();
    let rides = |changes: LocalChanges| {
        changes
            .changes
            .iter()
            .filter(|c| c.entity == "ride")
            .count()
    };

    assert_eq!(rides(a.sync.changes_since(0).await.unwrap()), 0);

    a.journal
        .finish(
            &header.recording_id,
            &finished(&events(), RecordEnd::Stopped, 3_000),
        )
        .await
        .unwrap();
    assert_eq!(
        rides(a.sync.changes_since(0).await.unwrap()),
        5,
        "it exists, with its summary, workout, plan and rating"
    );
}

#[tokio::test]
async fn the_intervals_athlete_syncs_and_another_one_disconnects_the_other_device() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.intervals.connect("i1", Some("Lyn")).await.unwrap();

    send(&a, &b).await;
    let there = b.intervals.account().await.unwrap().unwrap();
    assert_eq!(there.athlete_id, "i1");
    assert!(!there.connected, "B has no token of its own yet");

    b.intervals.connect("i1", Some("Lyn")).await.unwrap();
    a.intervals.connect("i2", Some("Kim")).await.unwrap();
    send(&a, &b).await;
    let there = b.intervals.account().await.unwrap().unwrap();
    assert_eq!(there.athlete_name.as_deref(), Some("Kim"));
    assert!(!there.connected, "B's token is Lyn's");
}

#[tokio::test]
async fn another_athlete_from_another_device_drops_what_this_one_kept_for_the_previous() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.intervals.connect("i1", Some("Lyn")).await.unwrap();
    let workout = a
        .library
        .create(&workout("Threshold", 1.0), &labels(&[]))
        .await
        .unwrap();
    let lyns = a
        .plans
        .plan(workout.id, 1_765_000_000_000, None)
        .await
        .unwrap();
    a.intervals.set_synced(lyns.id, 10, synced()).await.unwrap();
    completed(&a, header_at(unix_ms_now()), RecordEnd::Finished).await;
    assert_eq!(a.intervals.queue_new_rides(unix_ms_now()).await.unwrap(), 1);
    send(&a, &b).await;

    b.intervals.connect("i2", Some("Kim")).await.unwrap();
    let kims = b
        .plans
        .plan(
            b.library.list().await.unwrap()[0].id,
            1_765_100_000_000,
            None,
        )
        .await
        .unwrap();
    b.intervals.set_synced(kims.id, 20, synced()).await.unwrap();
    send(&b, &a).await;
    a.intervals.connect("i2", Some("Kim")).await.unwrap();

    assert!(
        a.intervals
            .due_uploads(i64::MAX, 10)
            .await
            .unwrap()
            .is_empty(),
        "Lyn's ride doesn't go to Kim"
    );
    let events: Vec<Option<i64>> = a
        .intervals
        .plans(0, i64::MAX, vec![])
        .await
        .unwrap()
        .into_iter()
        .map(|plan| plan.event_id)
        .collect();
    assert_eq!(events.len(), 2);
    assert!(events.contains(&None), "Lyn's link is gone: {events:?}");
    assert!(events.contains(&Some(20)), "Kim's stays: {events:?}");
    send(&a, &b).await;
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn links_and_deletes_made_for_the_previous_athlete_after_the_change_are_left_out() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.intervals.connect("i1", Some("Lyn")).await.unwrap();
    let workout = a
        .library
        .create(&workout("Threshold", 1.0), &labels(&[]))
        .await
        .unwrap();
    let plan_at = |day: i64| 1_765_000_000_000 + day * 86_400_000;
    let mut plans = Vec::new();
    for day in 0..3 {
        plans.push(a.plans.plan(workout.id, plan_at(day), None).await.unwrap());
    }
    send(&a, &b).await;
    // B connects Kim. Before A hears of it, A links one plan to Lyn's event and deletes
    // another that was linked to one.
    b.intervals.connect("i2", Some("Kim")).await.unwrap();
    a.intervals
        .set_synced(plans[0].id, 10, synced())
        .await
        .unwrap();
    a.intervals
        .set_synced(plans[1].id, 11, synced())
        .await
        .unwrap();
    a.plans.delete(plans[1].id).await.unwrap();
    assert_eq!(a.intervals.deleted_events().await.unwrap(), [11]);

    exchange(&a, &b).await;

    for (device, store) in [("A", &a), ("B", &b)] {
        let linked: Vec<Option<i64>> = store
            .intervals
            .plans(0, i64::MAX, vec![10])
            .await
            .unwrap()
            .into_iter()
            .map(|plan| plan.event_id)
            .collect();
        assert_eq!(
            linked,
            [None, None],
            "{device}: Lyn's event is no link for Kim"
        );
        assert!(
            store.intervals.deleted_events().await.unwrap().is_empty(),
            "{device}: Kim's token can't delete Lyn's event"
        );
        assert_eq!(store.intervals.linked_plans().await.unwrap(), 0, "{device}");
    }
}

#[tokio::test]
async fn a_disconnected_device_loses_the_first_sync_of_the_athlete() {
    let ((_da, a), (_db, b)) = (store(), store());
    b.intervals.connect("i2", Some("Kim")).await.unwrap();
    a.intervals.connect("i1", Some("Lyn")).await.unwrap();
    a.intervals.disconnect().await.unwrap();
    // As the migration records a database from before syncing
    for store in [&a, &b] {
        store
            .sync
            .database
            .write(crate::retry::RetryPolicy::Interactive, |tx| {
                tx.execute_batch(&format!(
                    "DELETE FROM sync_clock; {}",
                    super::tables::backfill_sql(crate::schema::SCHEMA_VERSION)
                ))?;
                Ok(())
            })
            .await
            .unwrap();
    }

    exchange(&a, &b).await;

    let account = b.intervals.account().await.unwrap().unwrap();
    assert_eq!(
        (account.athlete_id.as_str(), account.connected),
        ("i2", true)
    );
    assert_eq!(
        a.intervals.account().await.unwrap().unwrap().athlete_id,
        "i2"
    );
}

#[tokio::test]
async fn a_plan_made_on_another_device_is_left_to_it_to_put_on_intervals() {
    let ((_da, a), (_db, b)) = (store(), store());
    b.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "B")
        .await
        .unwrap();
    let workout = a
        .library
        .create(&workout("Threshold", 1.0), &labels(&[]))
        .await
        .unwrap();
    a.plans
        .plan(workout.id, 1_765_000_000_000, None)
        .await
        .unwrap();
    send(&a, &b).await;
    let mine = b.library.list().await.unwrap()[0].id;
    b.plans.plan(mine, 1_765_000_000_000, None).await.unwrap();

    let plans = b.intervals.plans(0, i64::MAX, vec![]).await.unwrap();

    let held: Vec<bool> = plans.iter().map(|plan| plan.held_back).collect();
    assert_eq!(held.iter().filter(|h| **h).count(), 1, "A's: {held:?}");
    assert_eq!(held.len(), 2);
    assert!(
        a.intervals
            .plans(0, i64::MAX, vec![])
            .await
            .unwrap()
            .iter()
            .all(|plan| !plan.held_back),
        "A doesn't sync, and made it"
    );
}

#[tokio::test]
async fn another_storage_forgets_the_devices_of_the_one_before() {
    let ((_da, a), (_db, b)) = (store(), store());
    for (store, name) in [(&a, "Laptop"), (&b, "Phone")] {
        store
            .sync
            .connect(SyncProvider::Folder, None, Some("/sync"), name)
            .await
            .unwrap();
    }
    exchange(&a, &b).await;
    assert_eq!(a.sync.devices().await.unwrap().len(), 2);

    a.sync
        .connect(SyncProvider::Folder, None, Some("/elsewhere"), "Laptop")
        .await
        .unwrap();

    let names: Vec<String> = a
        .sync
        .devices()
        .await
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(names, ["Laptop"]);
    assert!(
        !b.sync.removed().await.unwrap() && {
            send(&a, &b).await;
            !b.sync.removed().await.unwrap()
        },
        "forgetting it is no removal"
    );
    send(&b, &a).await;
    assert_eq!(
        a.sync.devices().await.unwrap().len(),
        2,
        "its files bring it back"
    );
}

#[tokio::test]
async fn devices_are_named_renamed_and_removed_on_every_device() {
    let ((_da, a), (_db, b)) = (store(), store());
    a.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "Laptop")
        .await
        .unwrap();
    b.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "Phone")
        .await
        .unwrap();
    exchange(&a, &b).await;
    let names = |devices: Vec<SyncDevice>| {
        devices
            .into_iter()
            .map(|d| (d.name, d.this_device))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(a.sync.devices().await.unwrap()),
        [("Laptop".into(), true), ("Phone".into(), false)]
    );

    let phone = b.sync.site_id().await.unwrap();
    a.sync.rename_device(&phone, " Pixel ").await.unwrap();
    send(&a, &b).await;
    assert_eq!(
        names(b.sync.devices().await.unwrap()),
        [("Pixel".into(), true), ("Laptop".into(), false)]
    );

    a.sync.remove_device(&phone).await.unwrap();
    send(&a, &b).await;
    assert_eq!(a.sync.removed_devices().await.unwrap(), [phone]);
    assert!(b.sync.removed().await.unwrap(), "B hears it was removed");
    assert!(!a.sync.removed().await.unwrap());
    let own = a.sync.site_id().await.unwrap();
    a.sync.remove_device(&own).await.unwrap();
    assert_eq!(
        names(a.sync.devices().await.unwrap()),
        [("Laptop".into(), true)],
        "not itself"
    );
}

#[tokio::test]
async fn a_device_that_starts_over_uploads_everything_again_under_a_new_name() {
    let (_da, a) = store();
    a.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "Laptop")
        .await
        .unwrap();
    a.library
        .import(FILE, &workout("Sweet spot", 0.9))
        .await
        .unwrap();
    let own = changes_of(&a).await;
    a.sync
        .uploaded(3, own.changes.len() as i64 + 100)
        .await
        .unwrap();
    assert!(a.sync.wrote(own.clone()).await.unwrap());
    let mut copy = own.clone();
    copy.changes[0].version += 1;
    assert!(!a.sync.wrote(copy).await.unwrap(), "a change it never saw");

    let old = a.sync.site_id().await.unwrap();
    a.sync
        .start_over_as_new_device("Laptop (copy)")
        .await
        .unwrap();

    let new = a.sync.site_id().await.unwrap();
    assert_ne!(new, old);
    let account = a.sync.account().await.unwrap().unwrap();
    assert_eq!((account.next_seq, account.exported_version), (1, 0));
    let again = a.sync.changes_since(0).await.unwrap().changes;
    assert!(again.iter().all(|c| c.site == new), "{again:?}");
    assert!(again.iter().any(|c| c.entity == "workout"));
}

#[tokio::test]
async fn the_rider_chooses_which_profile_to_keep_after_connecting() {
    let ((_da, a), (_db, b)) = (store(), store());
    b.profiles.save(&profile("Kim", Some(200))).await.unwrap();
    later().await;
    a.profiles.save(&profile("Lyn", Some(250))).await.unwrap();
    b.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "B")
        .await
        .unwrap();

    send(&a, &b).await;
    assert_eq!(
        b.profiles.get().await.unwrap().unwrap().name,
        "Lyn",
        "the later one"
    );
    let choice = b.sync.profile_choice(true).await.unwrap().unwrap();
    assert_eq!(choice.this_device, profile("Kim", Some(200)));
    assert_eq!(choice.synced, profile("Lyn", Some(250)));

    b.sync.keep_profile(true).await.unwrap();
    assert_eq!(b.sync.profile_choice(true).await.unwrap(), None);
    send(&b, &a).await;
    assert_eq!(
        a.profiles.get().await.unwrap(),
        Some(profile("Kim", Some(200)))
    );
}

#[tokio::test]
async fn the_first_device_to_sync_has_no_profile_to_choose_until_others_arrive() {
    let (_da, a) = store();
    a.profiles.save(&profile("Lyn", Some(250))).await.unwrap();
    a.sync
        .connect(SyncProvider::Folder, None, Some("/sync"), "A")
        .await
        .unwrap();
    a.profiles.save(&profile("Lyn", Some(255))).await.unwrap();

    assert_eq!(a.sync.profile_choice(false).await.unwrap(), None);
    // A round while it is alone in the storage: its profile as it is now is the one to offer
    a.sync.refresh_profile_before().await.unwrap();
    assert_eq!(
        a.sync.profile_choice(true).await.unwrap(),
        None,
        "the others brought the same profile: settled for good"
    );
    a.profiles.save(&profile("Lyn", Some(260))).await.unwrap();
    assert_eq!(a.sync.profile_choice(true).await.unwrap(), None);
}

#[tokio::test]
async fn a_built_in_workout_s_link_and_its_new_length_reach_the_other_device() {
    let (_dir_a, a) = store();
    let (_dir_b, b) = store();
    let link = |minutes| RecipeLink {
        recipe_id: "vo2max".into(),
        minutes,
    };
    let entry = a
        .library
        .add_from_recipe(&workout("VO2max intervals", 1.15), None, &link(60))
        .await
        .unwrap();
    send(&a, &b).await;
    let on_b = only_workout(&b).await;
    assert_eq!(
        b.library.get(on_b).await.unwrap().entry.recipe,
        Some(link(60))
    );

    later().await;
    b.library
        .remake(on_b, &workout("VO2max intervals", 1.1), &link(90))
        .await
        .unwrap();
    send(&b, &a).await;
    let on_a = a.library.get(entry.id).await.unwrap();
    assert_eq!(on_a.entry.recipe, Some(link(90)));
    assert_eq!(on_a.blocks, workout("VO2max intervals", 1.1).blocks);

    later().await;
    a.library
        .update(entry.id, &workout("Mine now", 1.2), &labels(&[]))
        .await
        .unwrap();
    send(&a, &b).await;
    assert_eq!(b.library.get(on_b).await.unwrap().entry.recipe, None);
    assert_same(&a, &b).await;
}

#[tokio::test]
async fn a_workouts_cues_and_their_removal_reach_the_other_device() {
    let (_dir_a, a) = store();
    let (_dir_b, b) = store();
    let mut with_cues = workout("Tempo", 0.8);
    with_cues.cues = vec![fiets_workout::workout_parser::Cue {
        block: 0,
        offset_ms: 300_000,
        message: "Halfway".into(),
        duration_ms: Some(5_000),
    }];
    let entry = a.library.create(&with_cues, &labels(&[])).await.unwrap();
    send(&a, &b).await;
    let on_b = only_workout(&b).await;
    assert_eq!(b.library.get(on_b).await.unwrap().cues, with_cues.cues);

    later().await;
    b.library
        .update(on_b, &workout("Tempo", 0.8), &labels(&[]))
        .await
        .unwrap();
    send(&b, &a).await;
    assert_eq!(a.library.get(entry.id).await.unwrap().cues, vec![]);
    assert_same(&a, &b).await;
}

/** A's changes as one file */
async fn changes_of(store: &Store) -> ChangeSet {
    let local = store.sync.changes_since(0).await.unwrap();
    ChangeSet {
        site: store.sync.site_id().await.unwrap(),
        seq: 1,
        kind: ChangeSetKind::Changes,
        created_at: 0,
        changes: local.changes,
    }
}

/** Merges everything `from` has into `to` */
async fn send(from: &Store, to: &Store) -> MergeReport {
    let snapshot = from.sync.snapshot().await.unwrap();
    to.sync
        .merge(ChangeSet {
            site: from.sync.site_id().await.unwrap(),
            seq: 1,
            kind: ChangeSetKind::Snapshot,
            created_at: 0,
            changes: snapshot.changes,
        })
        .await
        .unwrap()
}

/** Both ways, A's first: what B has then includes A's */
async fn exchange(a: &Store, b: &Store) {
    send(a, b).await;
    send(b, a).await;
}

/** Both devices hold the same synced data */
async fn assert_same(a: &Store, b: &Store) {
    let fields = |changes: LocalChanges| {
        changes
            .changes
            .into_iter()
            .map(|c| (c.entity, c.key, c.field, c.value, c.version))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields(a.sync.snapshot().await.unwrap()),
        fields(b.sync.snapshot().await.unwrap())
    );
    let library = |entries: Vec<crate::workout_library::LibraryEntry>| {
        entries
            .into_iter()
            .map(|e| (e.name, e.duration_ms, e.imported_at, e.labels))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        library(a.library.list().await.unwrap()),
        library(b.library.list().await.unwrap())
    );
    let plans = |plans: Vec<crate::planned_workouts::PlannedWorkout>| {
        plans
            .into_iter()
            .map(|p| (p.planned_for, p.workout_name, p.note, p.created_at))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        plans(a.plans.list(0, i64::MAX).await.unwrap()),
        plans(b.plans.list(0, i64::MAX).await.unwrap())
    );
    assert_eq!(
        a.profiles.get().await.unwrap(),
        b.profiles.get().await.unwrap()
    );
}

async fn only_workout(store: &Store) -> WorkoutId {
    let list = store.library.list().await.unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    list[0].id
}

/** What intervals.icu's plan sync does when it links a plan to an event */
async fn link_event(store: &Store, plan: i64, event: i64) {
    store
        .database
        .write(RetryPolicy::Interactive, move |tx| {
            tx.execute(
                "UPDATE planned_workouts SET intervals_event_id = ?1 WHERE id = ?2",
                params![event, plan],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

/** Lets the wall clock move on, so the next edit is later to every device */
async fn later() {
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
}

fn workout(name: &str, power: f64) -> Workout {
    Workout {
        name: name.into(),
        blocks: vec![Block::SteadyState {
            duration_ms: 600_000,
            power,
            cadence: None,
        }],
        cues: vec![],
    }
}

fn labels(tags: &[&str]) -> WorkoutLabels {
    WorkoutLabels {
        category: None,
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
    }
}

fn profile(name: &str, ftp_w: Option<u16>) -> UserProfile {
    UserProfile {
        name: name.into(),
        weight_g: Some(70_000),
        ftp_w,
        date_format: DateFormat::System,
        weight_unit: WeightUnit::Kg,
    }
}

fn synced() -> crate::intervals::SyncedState {
    crate::intervals::SyncedState {
        planned_for: 1_765_000_000_000,
        content: "zwo".to_owned(),
        updated: None,
    }
}
