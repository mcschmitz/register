use std::collections::HashMap;
use std::time::Duration;

use register_core::engine::Secret;
use register_core::provision::google::{ApiError, GoogleApi, HttpGoogleApi};
use register_core::store::Bucket;
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;

use super::poll::{Check, eventually};

// Google can leave the permissions probe unanswered. Read the actual access policy instead.
pub(super) async fn member_cannot_read_policy(bucket: &Bucket, key: &Secret) {
    let Bucket::Gcs { bucket } = bucket else {
        unreachable!()
    };
    let api = HttpGoogleApi::new(bucket, key).unwrap();
    assert!(matches!(
        api.bucket_policy(bucket).await,
        Err(ApiError::Denied)
    ));
}

#[derive(Deserialize)]
struct Key {
    client_email: String,
    private_key_id: String,
}

// The owner can list service accounts but cannot list their keys. Check Google's public
// certificates for the exact key that joined, independently of any cached access token.
pub(super) async fn certificate(key: &Secret, present: bool) {
    let key: Key = serde_json::from_str(key.expose()).unwrap();
    let mut url = Url::parse("https://www.googleapis.com/robot/v1/metadata/x509").unwrap();
    url.path_segments_mut().unwrap().push(&key.client_email);
    let client = Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap();
    let what = if present {
        "Google publishing the member certificate"
    } else {
        "Google withdrawing the member certificate"
    };
    eventually(what, 600, async || {
        let response = client
            .get(url.clone())
            .header("Cache-Control", "no-cache")
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) if error.is_connect() || error.is_timeout() => {
                return Check::Retry("certificate request unavailable");
            }
            Err(_) => return Check::Failed("certificate request failed"),
        };
        let published = match response.status() {
            StatusCode::NOT_FOUND => false,
            StatusCode::OK => {
                let bytes = match response.bytes().await {
                    Ok(bytes) => bytes,
                    Err(error) if error.is_timeout() => {
                        return Check::Retry("certificate read timed out");
                    }
                    Err(_) => return Check::Failed("certificate read failed"),
                };
                let Ok(certs) = serde_json::from_slice::<HashMap<String, String>>(&bytes) else {
                    return Check::Failed("invalid certificate list");
                };
                certs.contains_key(&key.private_key_id)
            }
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                return Check::Retry("certificate service busy");
            }
            _ => return Check::Failed("unexpected certificate response"),
        };
        if published == present {
            Check::Ready
        } else {
            Check::Retry("certificate publication unchanged")
        }
    })
    .await;
}
