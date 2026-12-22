use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;

use object_store::path::Path;
use object_store::{BackoffConfig, ClientOptions, RetryConfig};

use super::*;
use crate::store::location::{amazon, google};
use crate::store::{RemoteStore, Secret, StoreError, keys};

/// Answers every request with `status`, sent at `date`, or closes the connection without one.
fn storage(status: Option<&'static str>, date: Timestamp) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let date = date.utc().strftime("%a, %d %b %Y %H:%M:%S GMT").to_string();
    std::thread::spawn(move || {
        for connection in listener.incoming() {
            let mut connection = connection.unwrap();
            let mut head = Vec::new();
            let mut byte = [0];
            while !head.ends_with(b"\r\n\r\n") && connection.read(&mut byte).unwrap_or(0) > 0 {
                head.push(byte[0]);
            }
            if let Some(status) = status {
                let _ = write!(
                    connection,
                    "HTTP/1.1 {status}\r\ndate: {date}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                );
            }
        }
    });
    url
}

/// Google with a token signed for the hour from now on, and Amazon.
fn both(url: &str) -> [(&'static str, RemoteStore); 2] {
    let retry = RetryConfig {
        max_retries: 1,
        backoff: BackoffConfig {
            init_backoff: Duration::from_millis(1),
            ..BackoffConfig::default()
        },
        ..RetryConfig::default()
    };
    let http = ClientOptions::new().with_allow_http(true);
    let now = Timestamp::now().unix_millis() / 1000;
    let claims = format!(r#"{{"iat":{now},"exp":{}}}"#, now + 3600);
    let token = format!("e30.{}.c2ln", BASE64URL_NOPAD.encode(claims.as_bytes()));
    let key = r#"{"private_key":"","private_key_id":"","client_email":"","disable_oauth":true}"#;
    let google = google("bucket", &Secret::new(key))
        .with_bearer_token(token)
        .with_base_url(url)
        .with_client_options(http.clone())
        .with_retry(retry.clone())
        .build()
        .unwrap();
    let amazon = amazon("bucket", "id", &Secret::new("secret"))
        .with_endpoint(url)
        .with_client_options(http)
        .with_retry(retry)
        .build()
        .unwrap();
    [
        ("Google", RemoteStore::new(Arc::new(google), "").unwrap()),
        ("Amazon", RemoteStore::new(Arc::new(amazon), "").unwrap()),
    ]
}

async fn failures(url: &str) -> Vec<(String, StoreError)> {
    let mut failures = Vec::new();
    for (provider, store) in both(url) {
        let (prefix, after) = (keys::projects(), Path::from("projects/0"));
        let list = store.list(&prefix).await.map(drop);
        let all = store.list_all(&prefix, None).await.map(drop);
        let later = store.list_all(&prefix, Some(&after)).await.map(drop);
        for (what, result) in [("list", list), ("all", all), ("later", later)] {
            failures.push((format!("{provider} {what}"), result.unwrap_err()));
        }
    }
    failures
}

#[tokio::test]
async fn a_refused_listing_says_that_access_was_refused() {
    for status in ["403 Forbidden", "401 Unauthorized"] {
        for (what, error) in failures(&storage(Some(status), Timestamp::now())).await {
            assert!(
                matches!(error, StoreError::PermissionDenied(_)),
                "{what}, {status}: {error:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_storage_that_fails_or_asks_to_slow_down_does_not_count_as_refusing() {
    for status in ["500 Internal Server Error", "429 Too Many Requests"] {
        for (what, error) in failures(&storage(Some(status), Timestamp::now())).await {
            assert!(
                matches!(error, StoreError::Storage(_)),
                "{what}, {status}: {error:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_listing_whose_connection_drops_does_not_count_as_refused() {
    for (what, error) in failures(&storage(None, Timestamp::now())).await {
        assert!(
            matches!(error, StoreError::Storage(_) | StoreError::Unreachable(_)),
            "{what}: {error:?}"
        );
    }
}

/// As with a wrong clock, or a token kept while the computer slept.
#[tokio::test]
async fn a_refusal_of_a_request_signed_for_another_time_does_not_say_access_was_refused() {
    let two_hours = Duration::from_secs(2 * 60 * 60);
    let now = Timestamp::now();
    for date in [
        now.saturating_sub(two_hours),
        now.checked_add(two_hours).unwrap(),
    ] {
        for (what, error) in failures(&storage(Some("403 Forbidden"), date)).await {
            assert!(
                matches!(error, StoreError::Storage(_)),
                "{what}, {date}: {error:?}"
            );
        }
    }
}
