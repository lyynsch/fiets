//! `FakeIntervals`: an intervals.icu calendar and activity list in memory, for the app's
//! tests.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use chrono::NaiveDate;

use crate::api::{
    ActivityUpload, EventChanges, EventId, IntervalsApi, PlannedEvent, UploadedActivity,
};
use crate::error::IntervalsError;

/**
 * Behaves like intervals.icu for what Fiets does: events with an `updated` that changes on
 * every write, creating by key, deleting, uploads, RPEs. `fail_next` makes the next call fail.
 */
#[derive(Default)]
pub struct FakeIntervals {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    events: BTreeMap<EventId, PlannedEvent>,
    next_id: i64,
    revision: u64,
    uploads: Vec<ActivityUpload>,
    rpes: Vec<(String, u8)>,
    calls: Vec<String>,
    failure: Option<IntervalsError>,
}

impl FakeIntervals {
    /** Puts an event on the calendar as intervals.icu would, returning it */
    pub fn add_event(&self, date: NaiveDate, name: &str, zwo: Option<&str>) -> PlannedEvent {
        self.with(|state| {
            let id = state.new_id();
            let event = PlannedEvent {
                id,
                date,
                name: name.to_owned(),
                updated: Some(state.revise()),
                external_id: None,
                sport: Some("Ride".into()),
                zwo: zwo.map(str::to_owned),
            };
            state.events.insert(id, event.clone());
            event
        })
    }

    /** Changes an event as the rider would on intervals.icu */
    pub fn edit_event(&self, id: EventId, edit: impl FnOnce(&mut PlannedEvent)) {
        self.with(|state| {
            let updated = state.revise();
            if let Some(event) = state.events.get_mut(&id) {
                edit(event);
                event.updated = Some(updated);
            }
        });
    }

    pub fn remove_event(&self, id: EventId) {
        self.with(|state| state.events.remove(&id));
    }

    pub fn events(&self) -> Vec<PlannedEvent> {
        self.with(|state| state.events.values().cloned().collect())
    }

    pub fn uploads(&self) -> Vec<ActivityUpload> {
        self.with(|state| state.uploads.clone())
    }

    /** The RPEs set so far, with their activities, oldest first */
    pub fn rpes(&self) -> Vec<(String, u8)> {
        self.with(|state| state.rpes.clone())
    }

    /** The calls so far, such as "list" or "update 3" */
    pub fn calls(&self) -> Vec<String> {
        self.with(|state| state.calls.clone())
    }

    pub fn fail_next(&self, error: IntervalsError) {
        self.with(|state| state.failure = Some(error));
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn call(&self, name: String) -> Result<(), IntervalsError> {
        self.with(|state| {
            state.calls.push(name);
            state.failure.take().map_or(Ok(()), Err)
        })
    }
}

impl State {
    fn new_id(&mut self) -> EventId {
        self.next_id += 1;
        EventId(self.next_id)
    }

    fn revise(&mut self) -> String {
        self.revision += 1;
        format!("r{}", self.revision)
    }
}

#[async_trait]
impl IntervalsApi for FakeIntervals {
    async fn list_planned(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedEvent>, IntervalsError> {
        self.call("list".into())?;
        Ok(self.with(|state| {
            state
                .events
                .values()
                .filter(|event| (oldest..=newest).contains(&event.date))
                .cloned()
                .collect()
        }))
    }

    async fn get_planned(&self, id: EventId) -> Result<Option<PlannedEvent>, IntervalsError> {
        self.call(format!("get {}", id.0))?;
        Ok(self.with(|state| state.events.get(&id).cloned()))
    }

    async fn create_planned(
        &self,
        key: &str,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError> {
        self.call(format!("create {key}"))?;
        Ok(self.with(|state| {
            let existing = state
                .events
                .values()
                .find(|event| event.external_id.as_deref() == Some(key))
                .map(|event| event.id);
            let id = existing.unwrap_or_else(|| state.new_id());
            let event = PlannedEvent {
                id,
                date: changes.date.unwrap_or_default(),
                name: changes.name.clone().unwrap_or_default(),
                updated: Some(state.revise()),
                external_id: Some(key.to_owned()),
                sport: Some("VirtualRide".into()),
                zwo: changes.zwo.clone(),
            };
            state.events.insert(id, event.clone());
            event
        }))
    }

    async fn update_planned(
        &self,
        id: EventId,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError> {
        self.call(format!("update {}", id.0))?;
        self.with(|state| {
            let updated = state.revise();
            let event = state.events.get_mut(&id).ok_or(IntervalsError::Http {
                status: 404,
                message: "Event not found".into(),
            })?;
            if let Some(date) = changes.date {
                event.date = date;
            }
            if let Some(name) = &changes.name {
                event.name.clone_from(name);
            }
            if let Some(zwo) = &changes.zwo {
                event.zwo = Some(zwo.clone());
            }
            event.updated = Some(updated);
            Ok(event.clone())
        })
    }

    async fn delete_planned(&self, id: EventId) -> Result<(), IntervalsError> {
        self.call(format!("delete {}", id.0))?;
        self.with(|state| state.events.remove(&id));
        Ok(())
    }

    async fn upload_activity(
        &self,
        upload: &ActivityUpload,
    ) -> Result<UploadedActivity, IntervalsError> {
        self.call(format!("upload {}", upload.external_id))?;
        Ok(self.with(|state| {
            state.uploads.push(upload.clone());
            UploadedActivity {
                activity_id: Some(format!("i{}", state.uploads.len())),
            }
        }))
    }

    async fn set_activity_rpe(&self, activity_id: &str, rpe: u8) -> Result<(), IntervalsError> {
        self.call(format!("rpe {activity_id}"))?;
        self.with(|state| state.rpes.push((activity_id.to_owned(), rpe)));
        Ok(())
    }

    async fn revoke(&self) -> Result<(), IntervalsError> {
        self.call("revoke".into())
    }
}
