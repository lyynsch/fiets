//! `IntervalsApi` over HTTPS, and intervals.icu's JSON (the only place that knows it).

use std::time::Duration;

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use chrono::NaiveDate;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::multipart::{Form, Part};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{Deserialize, Serialize};

use crate::api::{
    AccessToken, ActivityUpload, EventChanges, EventId, IntervalsApi, PlannedEvent,
    UploadedActivity,
};
use crate::error::IntervalsError;

const LOGGER_TARGET: &str = "IntervalsClient";

pub const BASE_URL: &str = "https://intervals.icu";
/** A generic name: intervals.icu's firewall may refuse a request without one */
pub(crate) const USER_AGENT: &str = concat!("Fiets/", env!("CARGO_PKG_VERSION"));
/** A call that takes longer fails, and is tried again later */
const TIMEOUT: Duration = Duration::from_secs(30);
/** "0" is the athlete the token belongs to */
const ATHLETE: &str = "/api/v1/athlete/0";
/** The longest an error body is quoted */
const MAX_MESSAGE_CHARS: usize = 300;

/**
 * The rider's intervals.icu account, through the token they gave Fiets.
 */
#[derive(Clone)]
pub struct IntervalsClient {
    http: reqwest::Client,
    base_url: String,
    token: AccessToken,
}

impl IntervalsClient {
    pub fn new(token: AccessToken) -> Result<IntervalsClient, IntervalsError> {
        IntervalsClient::with_base_url(token, BASE_URL)
    }

    pub fn with_base_url(
        token: AccessToken,
        base_url: impl Into<String>,
    ) -> Result<IntervalsClient, IntervalsError> {
        Ok(IntervalsClient {
            http: http_client()?,
            base_url: base_url.into(),
            token,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{ATHLETE}{path}", self.base_url)
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, IntervalsError> {
        let response = request.bearer_auth(self.token.secret()).send().await?;
        check(response).await
    }

    /** The .zwo of an event whose listing had none, None if intervals.icu can't write one */
    async fn download_zwo(&self, id: EventId) -> Result<Option<String>, IntervalsError> {
        let request = self
            .http
            .get(self.url(&format!("/events/{}/download.zwo", id.0)));
        match self.send(request).await {
            Ok(response) => Ok(Some(response.text().await?)),
            Err(IntervalsError::Http {
                status: 404 | 422 | 400,
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn planned_event(&self, event: EventJson) -> Result<PlannedEvent, IntervalsError> {
        let has_steps = event.has_steps();
        let mut planned = event.into_planned()?;
        if planned.zwo.is_none() && has_steps {
            planned.zwo = self.download_zwo(planned.id).await?;
        }
        Ok(planned)
    }
}

#[async_trait]
impl IntervalsApi for IntervalsClient {
    async fn list_planned(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedEvent>, IntervalsError> {
        let request = self.http.get(self.url("/events")).query(&[
            ("oldest", oldest.to_string()),
            ("newest", newest.to_string()),
            ("category", "WORKOUT".to_owned()),
            ("ext", "zwo".to_owned()),
        ]);
        let events: Vec<EventJson> = self.send(request).await?.json().await?;
        let mut planned = Vec::with_capacity(events.len());
        for event in events {
            planned.push(self.planned_event(event).await?);
        }
        Ok(planned)
    }

    async fn get_planned(&self, id: EventId) -> Result<Option<PlannedEvent>, IntervalsError> {
        let request = self
            .http
            .get(self.url(&format!("/events/{}", id.0)))
            .query(&[("ext", "zwo")]);
        let event: EventJson = match self.send(request).await {
            Ok(response) => response.json().await?,
            Err(IntervalsError::Http { status: 404, .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        if event.category.as_deref().is_some_and(|c| c != "WORKOUT") {
            return Ok(None);
        }
        self.planned_event(event).await.map(Some)
    }

    async fn create_planned(
        &self,
        key: &str,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError> {
        let event = EventWrite::of(changes, Some(key));
        let request = self
            .http
            .post(self.url("/events/bulk"))
            .query(&[
                ("upsert", "true"),
                ("upsertOnUid", "false"),
                ("updatePlanApplied", "false"),
            ])
            .json(&[event]);
        let events: Vec<EventJson> = self.send(request).await?.json().await?;
        let event = events.into_iter().next().ok_or_else(|| {
            IntervalsError::InvalidResponse("no event came back for the one created".into())
        })?;
        self.planned_event(event).await
    }

    async fn update_planned(
        &self,
        id: EventId,
        changes: &EventChanges,
    ) -> Result<PlannedEvent, IntervalsError> {
        let request = self
            .http
            .put(self.url(&format!("/events/{}", id.0)))
            .json(&EventWrite::of(changes, None));
        let event: EventJson = self.send(request).await?.json().await?;
        self.planned_event(event).await
    }

    async fn delete_planned(&self, id: EventId) -> Result<(), IntervalsError> {
        let request = self.http.delete(self.url(&format!("/events/{}", id.0)));
        match self.send(request).await {
            Ok(_) | Err(IntervalsError::Http { status: 404, .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn upload_activity(
        &self,
        upload: &ActivityUpload,
    ) -> Result<UploadedActivity, IntervalsError> {
        let file = Part::bytes(upload.fit.clone())
            .file_name(format!("fiets-{}.fit", upload.external_id))
            .mime_str("application/octet-stream")?;
        let mut query = vec![
            ("name", upload.name.clone()),
            ("external_id", upload.external_id.clone()),
            ("device_name", "Fiets".to_owned()),
        ];
        if let Some(event) = upload.paired_event {
            query.push(("paired_event_id", event.0.to_string()));
        }
        let request = self
            .http
            .post(self.url("/activities"))
            .query(&query)
            .multipart(Form::new().part("file", file));
        let response: UploadJson = self.send(request).await?.json().await?;
        Ok(response.into())
    }

    async fn set_activity_rpe(&self, activity_id: &str, rpe: u8) -> Result<(), IntervalsError> {
        let request = self
            .http
            .put(format!("{}/api/v1/activity/{activity_id}", self.base_url))
            .json(&ActivityRpeWrite { icu_rpe: rpe });
        self.send(request).await?;
        Ok(())
    }

    async fn revoke(&self) -> Result<(), IntervalsError> {
        let request = self
            .http
            .delete(format!("{}/api/v1/disconnect-app", self.base_url));
        match self.send(request).await {
            Ok(_) | Err(IntervalsError::Unauthorized) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

pub(crate) fn http_client() -> Result<reqwest::Client, IntervalsError> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
        .build()?)
}

/** The response, or the error its status means, with what the body says */
pub(crate) async fn check(response: Response) -> Result<Response, IntervalsError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let retry_after = retry_after(response.headers());
    let body = response.text().await.unwrap_or_default();
    log::debug!(target: LOGGER_TARGET, "intervals.icu answered {status}: {body}");
    Err(match status {
        StatusCode::UNAUTHORIZED => IntervalsError::Unauthorized,
        StatusCode::FORBIDDEN => IntervalsError::Forbidden(message(&body)),
        StatusCode::TOO_MANY_REQUESTS => IntervalsError::RateLimited { retry_after },
        _ => IntervalsError::Http {
            status: status.as_u16(),
            message: message(&body),
        },
    })
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers.get(RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

/** What an error body says: its `error` or `message`, else the text, shortened */
fn message(body: &str) -> String {
    #[derive(Deserialize)]
    struct ErrorJson {
        error: Option<String>,
        message: Option<String>,
    }
    let text = serde_json::from_str::<ErrorJson>(body)
        .ok()
        .and_then(|json| json.error.or(json.message))
        .unwrap_or_else(|| body.trim().to_owned());
    text.chars().take(MAX_MESSAGE_CHARS).collect()
}

/** An event as intervals.icu sends it, with the fields Fiets reads */
#[derive(Debug, Deserialize)]
struct EventJson {
    id: i64,
    start_date_local: String,
    category: Option<String>,
    name: Option<String>,
    #[serde(rename = "type")]
    sport: Option<String>,
    updated: Option<String>,
    external_id: Option<String>,
    /** With `ext=zwo`, on the event or in its `workout` */
    workout_file_base64: Option<String>,
    workout: Option<WorkoutFileJson>,
    workout_doc: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct WorkoutFileJson {
    workout_file_base64: Option<String>,
}

impl EventJson {
    /** Whether the event has a structured workout, which intervals.icu can write as .zwo */
    fn has_steps(&self) -> bool {
        self.workout_doc
            .as_ref()
            .and_then(|doc| doc.get("steps"))
            .and_then(serde_json::Value::as_array)
            .is_some_and(|steps| !steps.is_empty())
    }

    fn into_planned(self) -> Result<PlannedEvent, IntervalsError> {
        let date = self
            .start_date_local
            .get(..10)
            .and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok())
            .ok_or_else(|| {
                IntervalsError::InvalidResponse(format!(
                    "event {} has no date: {:?}",
                    self.id, self.start_date_local
                ))
            })?;
        let encoded = self
            .workout_file_base64
            .or_else(|| self.workout.and_then(|w| w.workout_file_base64));
        let zwo = match encoded {
            Some(encoded) => Some(decode_file(&encoded).ok_or_else(|| {
                IntervalsError::InvalidResponse(format!("event {}'s .zwo isn't base64", self.id))
            })?),
            None => None,
        };
        Ok(PlannedEvent {
            id: EventId(self.id),
            date,
            name: self.name.unwrap_or_default(),
            updated: self.updated,
            external_id: self.external_id,
            sport: self.sport,
            zwo,
        })
    }
}

fn decode_file(encoded: &str) -> Option<String> {
    let bytes = BASE64.decode(encoded.trim()).ok()?;
    String::from_utf8(bytes).ok()
}

/** An event Fiets creates or changes; a field left None isn't sent */
#[derive(Debug, Serialize)]
struct EventWrite<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'static str>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    sport: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    external_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_date_local: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_contents: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filename: Option<&'static str>,
}

impl<'a> EventWrite<'a> {
    /** The changes; with a `key`, a new event Fiets creates */
    fn of(changes: &'a EventChanges, key: Option<&'a str>) -> EventWrite<'a> {
        let creating = key.is_some();
        EventWrite {
            category: creating.then_some("WORKOUT"),
            sport: creating.then_some("VirtualRide"),
            external_id: key,
            start_date_local: changes.date.map(|date| format!("{date}T00:00:00")),
            name: changes.name.as_deref(),
            file_contents: changes.zwo.as_deref(),
            filename: changes.zwo.as_ref().map(|_| "workout.zwo"),
        }
    }
}

/** The part of an activity `set_activity_rpe` changes; the rest stays as it is */
#[derive(Debug, Serialize)]
struct ActivityRpeWrite {
    icu_rpe: u8,
}

#[derive(Debug, Deserialize)]
struct UploadJson {
    id: Option<String>,
    #[serde(default)]
    activities: Vec<ActivityIdJson>,
}

#[derive(Debug, Deserialize)]
struct ActivityIdJson {
    id: Option<String>,
}

impl From<UploadJson> for UploadedActivity {
    fn from(json: UploadJson) -> UploadedActivity {
        UploadedActivity {
            activity_id: json
                .activities
                .into_iter()
                .find_map(|activity| activity.id)
                .or(json.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_a_listed_event_with_its_zwo() {
        let event: EventJson = serde_json::from_value(json!({
            "id": 42,
            "start_date_local": "2026-11-24T00:00:00",
            "category": "WORKOUT",
            "name": "4x8 threshold",
            "type": "Ride",
            "updated": "2026-11-20T08:01:02.123+00:00",
            "external_id": null,
            "workout_doc": { "steps": [ { "duration": 480 } ] },
            "workout_file_base64": BASE64.encode("<workout_file/>"),
            "icu_training_load": 80
        }))
        .unwrap();

        assert!(event.has_steps());
        assert_eq!(
            event.into_planned().unwrap(),
            PlannedEvent {
                id: EventId(42),
                date: NaiveDate::from_ymd_opt(2026, 11, 24).unwrap(),
                name: "4x8 threshold".into(),
                updated: Some("2026-11-20T08:01:02.123+00:00".into()),
                external_id: None,
                sport: Some("Ride".into()),
                zwo: Some("<workout_file/>".into()),
            }
        );
    }

    #[test]
    fn the_zwo_may_come_in_the_workout() {
        let event: EventJson = serde_json::from_value(json!({
            "id": 1,
            "start_date_local": "2026-11-24T06:30:00",
            "workout": { "workout_file_base64": BASE64.encode("<w/>") }
        }))
        .unwrap();

        assert!(!event.has_steps());
        assert_eq!(event.into_planned().unwrap().zwo.as_deref(), Some("<w/>"));
    }

    #[test]
    fn an_event_without_a_date_is_refused() {
        let event: EventJson =
            serde_json::from_value(json!({ "id": 1, "start_date_local": "soon" })).unwrap();

        assert!(matches!(
            event.into_planned(),
            Err(IntervalsError::InvalidResponse(_))
        ));
    }

    #[test]
    fn a_new_event_is_a_virtual_ride_workout_with_its_key() {
        let changes = EventChanges {
            date: NaiveDate::from_ymd_opt(2026, 11, 24),
            name: Some("Sweet spot".into()),
            zwo: Some("<workout_file/>".into()),
        };

        let json = serde_json::to_value(EventWrite::of(&changes, Some("plan-key"))).unwrap();

        assert_eq!(
            json,
            json!({
                "category": "WORKOUT",
                "type": "VirtualRide",
                "external_id": "plan-key",
                "start_date_local": "2026-11-24T00:00:00",
                "name": "Sweet spot",
                "file_contents": "<workout_file/>",
                "filename": "workout.zwo"
            })
        );
    }

    #[test]
    fn an_update_sends_only_what_changed() {
        let changes = EventChanges {
            date: NaiveDate::from_ymd_opt(2026, 11, 25),
            ..EventChanges::default()
        };

        let json = serde_json::to_value(EventWrite::of(&changes, None)).unwrap();

        assert_eq!(json, json!({ "start_date_local": "2026-11-25T00:00:00" }));
    }

    #[test]
    fn an_upload_answers_with_its_activity() {
        let new: UploadJson = serde_json::from_value(json!({
            "icu_athlete_id": "i1", "id": "i9", "activities": [ { "id": "i123" } ]
        }))
        .unwrap();
        let duplicate: UploadJson = serde_json::from_value(json!({ "id": "i9" })).unwrap();

        assert_eq!(
            UploadedActivity::from(new).activity_id.as_deref(),
            Some("i123")
        );
        assert_eq!(
            UploadedActivity::from(duplicate).activity_id.as_deref(),
            Some("i9")
        );
    }

    #[test]
    fn an_rpe_changes_only_the_rpe() {
        let json = serde_json::to_value(ActivityRpeWrite { icu_rpe: 5 }).unwrap();

        assert_eq!(json, json!({ "icu_rpe": 5 }));
    }

    #[test]
    fn an_error_body_is_quoted_short() {
        assert_eq!(message(r#"{"error":"Bad date"}"#), "Bad date");
        assert_eq!(message("  plain  "), "plain");
        assert_eq!(message(&"x".repeat(1_000)).len(), MAX_MESSAGE_CHARS);
    }
}
