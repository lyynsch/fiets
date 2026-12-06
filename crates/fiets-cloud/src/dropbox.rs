//! Dropbox, through the app's own folder (`Apps/Fiets`): the "App folder" permission, so Fiets
//! sees nothing else of the rider's Dropbox.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

use crate::error::CloudError;
use crate::folder::CloudFolder;
use crate::http::{check, client};
use crate::oauth::OAuthClient;
use crate::tokens::{with_token, TokenSource};

const PROVIDER: &str = "Dropbox";
const API: &str = "https://api.dropboxapi.com/2";
const CONTENT: &str = "https://content.dropboxapi.com/2";

/** Dropbox's OAuth, with a refresh token (`token_access_type=offline`) */
pub fn oauth_client(client_id: String) -> OAuthClient {
    OAuthClient {
        provider: PROVIDER,
        authorize_url: "https://www.dropbox.com/oauth2/authorize",
        token_url: "https://api.dropboxapi.com/oauth2/token",
        client_id,
        client_secret: None,
        // The app's permissions are set where it is registered: files.content.read and
        // .write, account_info.read.
        scope: None,
        extra: &[("token_access_type", "offline")],
        redirect_host: "127.0.0.1",
    }
}

pub struct Dropbox {
    tokens: Arc<TokenSource>,
    http: reqwest::Client,
}

impl Dropbox {
    pub fn new(tokens: Arc<TokenSource>) -> Result<Dropbox, CloudError> {
        Ok(Dropbox {
            tokens,
            http: client()?,
        })
    }

    /** The account's email, or its name */
    pub async fn account_name(&self) -> Result<Option<String>, CloudError> {
        #[derive(Deserialize)]
        struct Account {
            email: Option<String>,
            name: Option<Name>,
        }
        #[derive(Deserialize)]
        struct Name {
            display_name: Option<String>,
        }
        let account: Account = with_token(&self.tokens, |token| async move {
            let response = self
                .http
                .post(format!("{API}/users/get_current_account"))
                .bearer_auth(token)
                .header("Content-Type", "application/json")
                .body("null")
                .send()
                .await?;
            Ok(check(PROVIDER, response).await?.json().await?)
        })
        .await?;
        Ok(account
            .email
            .or_else(|| account.name.and_then(|name| name.display_name)))
    }

    async fn rpc(
        &self,
        endpoint: &str,
        body: serde_json::Value,
    ) -> Result<reqwest::Response, CloudError> {
        with_token(&self.tokens, |token| {
            let body = body.clone();
            async move {
                let response = self
                    .http
                    .post(format!("{API}/{endpoint}"))
                    .bearer_auth(token)
                    .json(&body)
                    .send()
                    .await?;
                check(PROVIDER, response).await
            }
        })
        .await
    }
}

#[async_trait]
impl CloudFolder for Dropbox {
    async fn list(&self) -> Result<Vec<String>, CloudError> {
        #[derive(Deserialize)]
        struct Page {
            entries: Vec<Entry>,
            cursor: String,
            has_more: bool,
        }
        #[derive(Deserialize)]
        struct Entry {
            #[serde(rename = ".tag")]
            tag: String,
            name: String,
        }
        let mut names = Vec::new();
        let mut page: Page = self
            .rpc("files/list_folder", json!({ "path": "", "limit": 2000 }))
            .await?
            .json()
            .await?;
        loop {
            names.extend(
                page.entries
                    .into_iter()
                    .filter(|entry| entry.tag == "file")
                    .map(|entry| entry.name),
            );
            if !page.has_more {
                break;
            }
            page = self
                .rpc(
                    "files/list_folder/continue",
                    json!({ "cursor": page.cursor }),
                )
                .await?
                .json()
                .await?;
        }
        Ok(names)
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        let argument = json!({ "path": format!("/{name}") }).to_string();
        let result = with_token(&self.tokens, |token| {
            let argument = argument.clone();
            async move {
                let response = self
                    .http
                    .post(format!("{CONTENT}/files/download"))
                    .bearer_auth(token)
                    .header("Dropbox-API-Arg", argument)
                    .send()
                    .await?;
                Ok(check(PROVIDER, response).await?.bytes().await?.to_vec())
            }
        })
        .await;
        not_found_as(result, name)
    }

    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError> {
        let argument =
            json!({ "path": format!("/{name}"), "mode": "overwrite", "mute": true }).to_string();
        with_token(&self.tokens, |token| {
            let (argument, bytes) = (argument.clone(), bytes.clone());
            async move {
                let response = self
                    .http
                    .post(format!("{CONTENT}/files/upload"))
                    .bearer_auth(token)
                    .header("Dropbox-API-Arg", argument)
                    .header("Content-Type", "application/octet-stream")
                    .body(bytes)
                    .send()
                    .await?;
                check(PROVIDER, response).await.map(|_| ())
            }
        })
        .await
    }

    async fn delete(&self, name: &str) -> Result<(), CloudError> {
        let result = self
            .rpc("files/delete_v2", json!({ "path": format!("/{name}") }))
            .await
            .map(|_| ());
        match not_found_as(result, name) {
            Err(CloudError::NotFound(_)) => Ok(()),
            other => other,
        }
    }
}

/** Dropbox answers a missing path with 409 and `not_found` in the body */
fn not_found_as<T>(result: Result<T, CloudError>, name: &str) -> Result<T, CloudError> {
    match result {
        Err(CloudError::Http {
            status: 409,
            message,
            ..
        }) if message.contains("not_found") => Err(CloudError::NotFound(name.to_owned())),
        other => other,
    }
}
