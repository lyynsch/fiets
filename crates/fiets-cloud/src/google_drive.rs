//! Google Drive, through its app data folder: hidden from the rider's Drive, and the only
//! files the `drive.appdata` scope lets Fiets see. Drive knows files by id, not by name, so
//! listing remembers which id each name has.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::error::CloudError;
use crate::folder::CloudFolder;
use crate::http::{check, client};
use crate::oauth::OAuthClient;
use crate::tokens::{with_token, TokenSource};

const PROVIDER: &str = "Google Drive";
const FILES: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD: &str = "https://www.googleapis.com/upload/drive/v3/files";

/**
 * Google's OAuth for a desktop app, with a refresh token (`access_type=offline`, and
 * `prompt=consent` so a second sign-in gets one too)
 */
pub fn oauth_client(client_id: String, client_secret: Option<String>) -> OAuthClient {
    OAuthClient {
        provider: PROVIDER,
        authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
        token_url: "https://oauth2.googleapis.com/token",
        client_id,
        client_secret,
        scope: Some("https://www.googleapis.com/auth/drive.appdata"),
        extra: &[("access_type", "offline"), ("prompt", "consent")],
        redirect_host: "127.0.0.1",
    }
}

pub struct GoogleDrive {
    tokens: Arc<TokenSource>,
    http: reqwest::Client,
    /** Each name's file id, from the last listing */
    ids: Mutex<HashMap<String, String>>,
}

impl GoogleDrive {
    pub fn new(tokens: Arc<TokenSource>) -> Result<GoogleDrive, CloudError> {
        Ok(GoogleDrive {
            tokens,
            http: client()?,
            ids: Mutex::new(HashMap::new()),
        })
    }

    /** The account's email, or its name */
    pub async fn account_name(&self) -> Result<Option<String>, CloudError> {
        #[derive(Deserialize)]
        struct About {
            user: Option<User>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct User {
            email_address: Option<String>,
            display_name: Option<String>,
        }
        let about: About = with_token(&self.tokens, |token| async move {
            let response = self
                .http
                .get("https://www.googleapis.com/drive/v3/about")
                .query(&[("fields", "user(displayName,emailAddress)")])
                .bearer_auth(token)
                .send()
                .await?;
            Ok(check(PROVIDER, response).await?.json().await?)
        })
        .await?;
        Ok(about
            .user
            .and_then(|user| user.email_address.or(user.display_name)))
    }

    /** The file id of `name`, listing again if it isn't known */
    async fn id(&self, name: &str) -> Result<Option<String>, CloudError> {
        if let Some(id) = self.ids.lock().await.get(name) {
            return Ok(Some(id.clone()));
        }
        self.list().await?;
        Ok(self.ids.lock().await.get(name).cloned())
    }
}

#[async_trait]
impl CloudFolder for GoogleDrive {
    async fn list(&self) -> Result<Vec<String>, CloudError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page {
            files: Vec<File>,
            next_page_token: Option<String>,
        }
        #[derive(Deserialize)]
        struct File {
            id: String,
            name: String,
        }
        let mut ids = HashMap::new();
        let mut page_token: Option<String> = None;
        loop {
            let page: Page = with_token(&self.tokens, |token| {
                let page_token = page_token.clone();
                async move {
                    let mut query = vec![
                        ("spaces", "appDataFolder".to_owned()),
                        ("fields", "nextPageToken,files(id,name)".to_owned()),
                        ("pageSize", "1000".to_owned()),
                    ];
                    if let Some(page_token) = page_token {
                        query.push(("pageToken", page_token));
                    }
                    let response = self
                        .http
                        .get(FILES)
                        .query(&query)
                        .bearer_auth(token)
                        .send()
                        .await?;
                    Ok(check(PROVIDER, response).await?.json().await?)
                }
            })
            .await?;
            for file in page.files {
                // Two of a name (a write that went through twice): the first listed is used.
                ids.entry(file.name).or_insert(file.id);
            }
            page_token = page.next_page_token;
            if page_token.is_none() {
                break;
            }
        }
        let names = ids.keys().cloned().collect();
        *self.ids.lock().await = ids;
        Ok(names)
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        let id = self
            .id(name)
            .await?
            .ok_or_else(|| CloudError::NotFound(name.to_owned()))?;
        with_token(&self.tokens, |token| {
            let id = id.clone();
            async move {
                let response = self
                    .http
                    .get(format!("{FILES}/{id}"))
                    .query(&[("alt", "media")])
                    .bearer_auth(token)
                    .send()
                    .await?;
                match check(PROVIDER, response).await {
                    Err(CloudError::Http { status: 404, .. }) => {
                        Err(CloudError::NotFound(name.to_owned()))
                    }
                    other => Ok(other?.bytes().await?.to_vec()),
                }
            }
        })
        .await
    }

    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError> {
        #[derive(Deserialize)]
        struct Created {
            id: String,
        }
        if let Some(id) = self.id(name).await? {
            return with_token(&self.tokens, |token| {
                let (id, bytes) = (id.clone(), bytes.clone());
                async move {
                    let response = self
                        .http
                        .patch(format!("{UPLOAD}/{id}"))
                        .query(&[("uploadType", "media")])
                        .bearer_auth(token)
                        .header("Content-Type", "application/octet-stream")
                        .body(bytes)
                        .send()
                        .await?;
                    check(PROVIDER, response).await.map(|_| ())
                }
            })
            .await;
        }
        let boundary = format!("fiets-{}", Uuid::new_v4().simple());
        let metadata = json!({ "name": name, "parents": ["appDataFolder"] }).to_string();
        let mut body = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{metadata}\r\n\
             --{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(&bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let created: Created = with_token(&self.tokens, |token| {
            let (body, boundary) = (body.clone(), boundary.clone());
            async move {
                let response = self
                    .http
                    .post(UPLOAD)
                    .query(&[("uploadType", "multipart"), ("fields", "id")])
                    .bearer_auth(token)
                    .header(
                        "Content-Type",
                        format!("multipart/related; boundary={boundary}"),
                    )
                    .body(body)
                    .send()
                    .await?;
                Ok(check(PROVIDER, response).await?.json().await?)
            }
        })
        .await?;
        self.ids.lock().await.insert(name.to_owned(), created.id);
        Ok(())
    }

    async fn delete(&self, name: &str) -> Result<(), CloudError> {
        let Some(id) = self.id(name).await? else {
            return Ok(());
        };
        let result = with_token(&self.tokens, |token| {
            let id = id.clone();
            async move {
                let response = self
                    .http
                    .delete(format!("{FILES}/{id}"))
                    .bearer_auth(token)
                    .send()
                    .await?;
                check(PROVIDER, response).await.map(|_| ())
            }
        })
        .await;
        self.ids.lock().await.remove(name);
        match result {
            Err(CloudError::Http { status: 404, .. }) => Ok(()),
            other => other,
        }
    }
}
