//! Two devices, each a database in a temp dir, edit offline and then merge each other's
//! changes: both must end with the same data, whatever order the files come in.

use fiets_workout::workout_parser::{Block, Workout};
use rusqlite::params;

use super::*;
use crate::test_support::store;
use crate::user_profiles::{DateFormat, UserProfile, WeightUnit};
use crate::workout_library::{WorkoutId, WorkoutLabels};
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
        ["", "blocks", "category", "imported_at", "name", "plan_only"]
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
        .connect(SyncProvider::Dropbox, Some("lyn"), None)
        .await
        .unwrap();
    a.sync.uploaded(3, 10).await.unwrap();

    let same = a
        .sync
        .connect(SyncProvider::Dropbox, Some("lyn"), None)
        .await
        .unwrap();
    assert_eq!((same.next_seq, same.exported_version), (4, 10));

    let other = a
        .sync
        .connect(SyncProvider::Folder, None, Some("/sync"))
        .await
        .unwrap();
    assert_eq!((other.next_seq, other.exported_version), (1, 0));
    assert_eq!(other.folder.as_deref(), Some("/sync"));

    a.sync.disconnect().await.unwrap();
    assert_eq!(a.sync.account().await.unwrap(), None);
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

fn workout(name: &str, power: f64) -> Workout {
    Workout {
        name: name.into(),
        blocks: vec![Block::SteadyState {
            duration_ms: 600_000,
            power,
            cadence: None,
        }],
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
