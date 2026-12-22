//! object_store turns every failed listing into one generic error and keeps the HTTP status in
//! types it does not export. Its HTTP client can be supplied from outside, so this one answers a
//! refused listing with an error of its own, which is found again in the source chain.

use std::time::Duration;

use async_trait::async_trait;
use data_encoding::BASE64URL_NOPAD;
use object_store::ClientOptions;
use object_store::client::{
    HttpClient, HttpConnector, HttpError, HttpErrorKind, HttpRequest, HttpResponse, HttpService,
    ReqwestConnector,
};
use serde::Deserialize;

use crate::timestamp::Timestamp;

#[derive(Debug, thiserror::Error)]
#[error("the storage refused the listing")]
pub(super) struct ListingRefused;

#[derive(Debug, Default)]
pub(super) struct Connector(ReqwestConnector);

impl HttpConnector for Connector {
    fn connect(&self, options: &ClientOptions) -> object_store::Result<HttpClient> {
        Ok(HttpClient::new(Client(self.0.connect(options)?)))
    }
}

#[derive(Debug)]
struct Client(HttpClient);

#[async_trait]
impl HttpService for Client {
    async fn call(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let listing = is_listing(&request).then(|| Accepted::of(&request));
        let response = self.0.execute(request).await?;
        match listing {
            Some(accepted)
                if matches!(response.status().as_u16(), 401 | 403)
                    && answered_within(&response, accepted.as_ref()) =>
            {
                // An unknown kind is not tried again.
                Err(HttpError::new(HttpErrorKind::Unknown, ListingRefused))
            }
            _ => Ok(response),
        }
    }
}

/// Google and Amazon list with the same query.
fn is_listing(request: &HttpRequest) -> bool {
    (request.uri().query()).is_some_and(|query| query.split('&').any(|part| part == "list-type=2"))
}

/// When the storage accepts a request, by the time it was signed for.
struct Accepted {
    from: Timestamp,
    until: Timestamp,
}

/// How far a computer's clock may be off: Amazon documents this much.
const CLOCK_MARGIN: Duration = Duration::from_secs(15 * 60);

impl Accepted {
    fn of(request: &HttpRequest) -> Option<Self> {
        let header = |name| request.headers().get(name)?.to_str().ok();
        if let Some(signed) = header("x-amz-date").and_then(Timestamp::parse) {
            return Some(Self {
                from: signed.saturating_sub(CLOCK_MARGIN),
                until: signed.checked_add(CLOCK_MARGIN)?,
            });
        }
        // Google's token is signed on this computer for an hour and then kept, also while the
        // computer sleeps.
        let token = header("authorization")?.strip_prefix("Bearer ")?;
        let claims = BASE64URL_NOPAD
            .decode(token.split('.').nth(1)?.as_bytes())
            .ok()?;
        let Claims { iat, exp } = serde_json::from_slice(&claims).ok()?;
        Some(Self {
            from: Timestamp::from_unix(iat, 0)?.saturating_sub(CLOCK_MARGIN),
            until: Timestamp::from_unix(exp, 0)?,
        })
    }
}

#[derive(Deserialize)]
struct Claims {
    iat: i64,
    exp: i64,
}

/// Whether the storage refused the access itself rather than the time of the request, going by
/// its own clock. A refusal over time says nothing about whether the access was removed.
fn answered_within(response: &HttpResponse, accepted: Option<&Accepted>) -> bool {
    let answered = (response.headers().get("date"))
        .and_then(|date| Timestamp::parse_http_date(date.to_str().ok()?));
    match (answered, accepted) {
        (Some(at), Some(accepted)) => (accepted.from..=accepted.until).contains(&at),
        _ => true,
    }
}

#[cfg(test)]
mod tests;
