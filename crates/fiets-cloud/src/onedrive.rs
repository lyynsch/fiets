//! OneDrive, personal or work, through the app's own folder (`Apps/Fiets`): the
//! `Files.ReadWrite.AppFolder` permission, so Fiets sees nothing else of the rider's files.

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;

use crate::error::CloudError;
use crate::folder::CloudFolder;
use crate::http::{check, client};
use crate::oauth::OAuthClient;
use crate::tokens::{with_token, TokenSource};

const PROVIDER: &str = "OneDrive";
const APP_FOLDER: &str = "https://graph.microsoft.com/v1.0/me/drive/special/approot";

/**
 * Microsoft's OAuth for a public client, personal and work accounts (`common`), with a
 * refresh token (`offline_access`). Its redirect for a desktop app names `localhost`, any port.
 */
pub fn oauth_client(client_id: String) -> OAuthClient {
    OAuthClient {
        provider: PROVIDER,
        authorize_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        client_id,
        client_secret: None,
        scope: Some("Files.ReadWrite.AppFolder offline_access"),
        extra: &[],
        redirect_host: "localhost",
    }
}

pub struct OneDrive {
    tokens: Arc<TokenSource>,
    http: reqwest::Client,
}

impl OneDrive {
    pub fn new(tokens: Arc<TokenSource>) -> Result<OneDrive, CloudError> {
        Ok(OneDrive {
            tokens,
            http: client()?,
        })
    }

    /** Whose drive the app folder is in, as far as it says */
    pub async fn account_name(&self) -> Result<Option<String>, CloudError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Item {
            created_by: Option<IdentitySet>,
        }
        #[derive(Deserialize)]
        struct IdentitySet {
            user: Option<Identity>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Identity {
            display_name: Option<String>,
        }
        let item: Item = with_token(&self.tokens, |token| async move {
            let response = self.http.get(APP_FOLDER).bearer_auth(token).send().await?;
            Ok(check(PROVIDER, response).await?.json().await?)
        })
        .await?;
        Ok(item
            .created_by
            .and_then(|by| by.user)
            .and_then(|user| user.display_name))
    }
}

#[async_trait]
impl CloudFolder for OneDrive {
    async fn list(&self) -> Result<Vec<String>, CloudError> {
        #[derive(Deserialize)]
        struct Page {
            value: Vec<Item>,
            #[serde(rename = "@odata.nextLink")]
            next_link: Option<String>,
        }
        #[derive(Deserialize)]
        struct Item {
            name: String,
            file: Option<serde_json::Value>,
        }
        let mut names = Vec::new();
        let mut url = format!("{APP_FOLDER}/children?$select=name,file&$top=1000");
        loop {
            let page: Page = with_token(&self.tokens, |token| {
                let url = url.clone();
                async move {
                    let response = self.http.get(url).bearer_auth(token).send().await?;
                    Ok(check(PROVIDER, response).await?.json().await?)
                }
            })
            .await?;
            names.extend(
                page.value
                    .into_iter()
                    .filter(|item| item.file.is_some())
                    .map(|item| item.name),
            );
            match page.next_link {
                Some(next) => url = next,
                None => break,
            }
        }
        Ok(names)
    }

    async fn read(&self, name: &str) -> Result<Vec<u8>, CloudError> {
        // Answered with a redirect to a download link, which reqwest follows without the token.
        with_token(&self.tokens, |token| async move {
            let response = self
                .http
                .get(format!("{APP_FOLDER}:/{name}:/content"))
                .bearer_auth(token)
                .send()
                .await?;
            match check(PROVIDER, response).await {
                Err(CloudError::Http { status: 404, .. }) => {
                    Err(CloudError::NotFound(name.to_owned()))
                }
                other => Ok(other?.bytes().await?.to_vec()),
            }
        })
        .await
    }

    async fn write(&self, name: &str, bytes: Vec<u8>) -> Result<(), CloudError> {
        // A simple upload takes up to 250 MB, far more than a sync file.
        with_token(&self.tokens, |token| {
            let bytes = bytes.clone();
            async move {
                let response = self
                    .http
                    .put(format!("{APP_FOLDER}:/{name}:/content"))
                    .bearer_auth(token)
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
        let result = with_token(&self.tokens, |token| async move {
            let response = self
                .http
                .delete(format!("{APP_FOLDER}:/{name}"))
                .bearer_auth(token)
                .send()
                .await?;
            check(PROVIDER, response).await.map(|_| ())
        })
        .await;
        match result {
            Err(CloudError::Http { status: 404, .. }) => Ok(()),
            other => other,
        }
    }
}
