use std::fmt;
use std::time::Duration;

use async_trait::async_trait;
use data_encoding::BASE64;
use object_store::gcp::{GcpCredentialProvider, GoogleCloudStorageBuilder};
use reqwest::{Method, StatusCode, Url};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::api::{ApiError, BucketSettings, GoogleApi, Policy, ServiceAccount};
use crate::provision::ProvisionError;
use crate::store::Secret;

const STORAGE: &str = "https://storage.googleapis.com/storage/v1";
const IAM: &str = "https://iam.googleapis.com/v1";
const RESOURCE_MANAGER: &str = "https://cloudresourcemanager.googleapis.com/v1";
const POLICY_VERSION: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(60);

/// [`GoogleApi`] over Google's REST APIs, authenticated as the admin service
/// account the same way `object_store` authenticates.
pub struct HttpGoogleApi {
    client: reqwest::Client,
    credentials: GcpCredentialProvider,
}

impl fmt::Debug for HttpGoogleApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HttpGoogleApi")
    }
}

impl HttpGoogleApi {
    pub fn new(bucket: &str, key: &Secret) -> Result<Self, ProvisionError> {
        let storage = GoogleCloudStorageBuilder::new()
            .with_bucket_name(bucket)
            .with_service_account_key(key.expose())
            .build()
            .map_err(|_| ProvisionError::InvalidCredential)?;
        let client = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| ProvisionError::Unreachable(Box::new(e)))?;
        Ok(Self {
            client,
            credentials: storage.credentials().clone(),
        })
    }

    async fn call(
        &self,
        method: Method,
        url: Url,
        body: Option<serde_json::Value>,
    ) -> Result<Vec<u8>, ApiError> {
        let token = self
            .credentials
            .get_credential()
            .await
            .map_err(|e| ApiError::Unreachable(Box::new(e)))?;
        let mut request = self.client.request(method, url).bearer_auth(&token.bearer);
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        let response = request
            .send()
            .await
            .map_err(|e| ApiError::Unreachable(Box::new(e)))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| ApiError::Unreachable(Box::new(e)))?;
        if status.is_success() {
            Ok(bytes.to_vec())
        } else {
            Err(error(status, &bytes))
        }
    }

    async fn call_json<T: DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Option<serde_json::Value>,
    ) -> Result<T, ApiError> {
        let bytes = self.call(method, url, body).await?;
        // No detail from the JSON error: a key creation response holds the key.
        serde_json::from_slice(&bytes).map_err(|_| ApiError::Failed {
            status: 200,
            message: "the response could not be read".into(),
        })
    }
}

fn url(base: &str, segments: &[&str], query: &[(&str, &str)]) -> Url {
    let mut url = Url::parse(base).expect("base URLs are valid");
    url.path_segments_mut()
        .expect("base URLs have a path")
        .extend(segments);
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    url
}

fn error(status: StatusCode, body: &[u8]) -> ApiError {
    #[derive(Deserialize)]
    struct Envelope {
        error: Detail,
    }
    #[derive(Deserialize)]
    struct Detail {
        #[serde(default)]
        message: String,
    }
    let message = serde_json::from_slice::<Envelope>(body)
        .map(|e| e.error.message)
        .unwrap_or_default();
    match status {
        StatusCode::NOT_FOUND => ApiError::NotFound,
        StatusCode::CONFLICT | StatusCode::PRECONDITION_FAILED => ApiError::Conflict,
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ApiError::Denied,
        StatusCode::BAD_REQUEST if message.contains("does not exist") => ApiError::NotYetVisible,
        _ => ApiError::Failed {
            status: status.as_u16(),
            message,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BucketResource {
    #[serde(default)]
    iam_configuration: IamConfiguration,
    #[serde(default)]
    soft_delete_policy: SoftDeletePolicy,
    #[serde(default)]
    lifecycle: Lifecycle,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IamConfiguration {
    #[serde(default)]
    uniform_bucket_level_access: Enabled,
    #[serde(default)]
    public_access_prevention: String,
}

#[derive(Default, Deserialize)]
struct Enabled {
    #[serde(default)]
    enabled: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SoftDeletePolicy {
    /// An int64, which the JSON API sends as a string.
    #[serde(default)]
    retention_duration_seconds: String,
}

#[derive(Default, Deserialize)]
struct Lifecycle {
    #[serde(default)]
    rule: Vec<LifecycleRule>,
}

#[derive(Deserialize)]
struct LifecycleRule {
    action: LifecycleAction,
}

#[derive(Deserialize)]
struct LifecycleAction {
    #[serde(rename = "type")]
    kind: String,
}

impl From<BucketResource> for BucketSettings {
    fn from(bucket: BucketResource) -> Self {
        Self {
            uniform_access: bucket.iam_configuration.uniform_bucket_level_access.enabled,
            public_access_prevented: bucket.iam_configuration.public_access_prevention
                == "enforced",
            soft_delete_seconds: bucket
                .soft_delete_policy
                .retention_duration_seconds
                .parse()
                .unwrap_or(0),
            aborts_incomplete_uploads: bucket
                .lifecycle
                .rule
                .iter()
                .any(|r| r.action.kind == "AbortIncompleteMultipartUpload"),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountResource {
    email: String,
    #[serde(default)]
    display_name: String,
}

impl From<AccountResource> for ServiceAccount {
    fn from(account: AccountResource) -> Self {
        Self {
            email: account.email,
            display_name: account.display_name,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountPage {
    #[serde(default)]
    accounts: Vec<AccountResource>,
    #[serde(default)]
    next_page_token: String,
}

#[derive(Deserialize)]
struct Permissions {
    /// Left out when the caller holds none of them.
    #[serde(default)]
    permissions: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyResource {
    private_key_data: String,
}

#[async_trait]
impl GoogleApi for HttpGoogleApi {
    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError> {
        let url = url(
            STORAGE,
            &["b", bucket],
            &[("fields", "iamConfiguration,softDeletePolicy,lifecycle")],
        );
        let resource: BucketResource = self.call_json(Method::GET, url, None).await?;
        Ok(resource.into())
    }

    async fn bucket_policy(&self, bucket: &str) -> Result<Policy, ApiError> {
        let version = POLICY_VERSION.to_string();
        let url = url(
            STORAGE,
            &["b", bucket, "iam"],
            &[("optionsRequestedPolicyVersion", &version)],
        );
        self.call_json(Method::GET, url, None).await
    }

    async fn bucket_permissions(
        &self,
        bucket: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        let query: Vec<(&str, &str)> = permissions.iter().map(|p| ("permissions", *p)).collect();
        let url = url(STORAGE, &["b", bucket, "iam", "testPermissions"], &query);
        let held: Permissions = self.call_json(Method::GET, url, None).await?;
        Ok(held.permissions)
    }

    async fn account_permissions(
        &self,
        project: &str,
        email: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        let resource = format!("{email}:testIamPermissions");
        let url = url(
            IAM,
            &["projects", project, "serviceAccounts", &resource],
            &[],
        );
        let body = serde_json::json!({ "permissions": permissions });
        let held: Permissions = self.call_json(Method::POST, url, Some(body)).await?;
        Ok(held.permissions)
    }

    async fn project_permissions(
        &self,
        project: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        let resource = format!("{project}:testIamPermissions");
        let url = url(RESOURCE_MANAGER, &["projects", &resource], &[]);
        let body = serde_json::json!({ "permissions": permissions });
        let held: Permissions = self.call_json(Method::POST, url, Some(body)).await?;
        Ok(held.permissions)
    }

    async fn set_bucket_policy(&self, bucket: &str, policy: &Policy) -> Result<(), ApiError> {
        let mut body = serde_json::to_value(policy).expect("policies serialize infallibly");
        body["version"] = POLICY_VERSION.into();
        let url = url(STORAGE, &["b", bucket, "iam"], &[]);
        self.call(Method::PUT, url, Some(body)).await.map(drop)
    }

    async fn create_service_account(
        &self,
        project: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<ServiceAccount, ApiError> {
        let url = url(IAM, &["projects", project, "serviceAccounts"], &[]);
        let body = serde_json::json!({
            "accountId": account_id,
            "serviceAccount": { "displayName": display_name },
        });
        let account: AccountResource = self.call_json(Method::POST, url, Some(body)).await?;
        Ok(account.into())
    }

    async fn service_accounts(&self, project: &str) -> Result<Vec<ServiceAccount>, ApiError> {
        let mut accounts = Vec::new();
        let mut token = String::new();
        loop {
            let mut query = vec![("pageSize", "100")];
            if !token.is_empty() {
                query.push(("pageToken", &token));
            }
            let url = url(IAM, &["projects", project, "serviceAccounts"], &query);
            let page: AccountPage = self.call_json(Method::GET, url, None).await?;
            accounts.extend(page.accounts.into_iter().map(Into::into));
            if page.next_page_token.is_empty() {
                return Ok(accounts);
            }
            token = page.next_page_token;
        }
    }

    async fn delete_service_account(&self, project: &str, email: &str) -> Result<(), ApiError> {
        let url = url(IAM, &["projects", project, "serviceAccounts", email], &[]);
        self.call(Method::DELETE, url, None).await.map(drop)
    }

    async fn create_key(&self, project: &str, email: &str) -> Result<Secret, ApiError> {
        let url = url(
            IAM,
            &["projects", project, "serviceAccounts", email, "keys"],
            &[],
        );
        let body = serde_json::json!({
            "privateKeyType": "TYPE_GOOGLE_CREDENTIALS_FILE",
            "keyAlgorithm": "KEY_ALG_RSA_2048",
        });
        let key: KeyResource = self.call_json(Method::POST, url, Some(body)).await?;
        let unreadable = || ApiError::Failed {
            status: 200,
            message: "the new key could not be read".into(),
        };
        let file = BASE64
            .decode(key.private_key_data.as_bytes())
            .map_err(|_| unreadable())?;
        String::from_utf8(file)
            .map(Secret::new)
            .map_err(|_| unreadable())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_settings_are_read_from_the_json_api_resource() {
        let json = r#"{
            "iamConfiguration": {
                "uniformBucketLevelAccess": {"enabled": true, "lockedTime": "2027-03-09T10:00:00Z"},
                "publicAccessPrevention": "enforced"
            },
            "softDeletePolicy": {"retentionDurationSeconds": "604800", "effectiveTime": "2026-12-09T10:00:00Z"},
            "lifecycle": {"rule": [{"action": {"type": "AbortIncompleteMultipartUpload"}, "condition": {"age": 7}}]}
        }"#;
        let settings: BucketSettings = serde_json::from_str::<BucketResource>(json).unwrap().into();
        assert_eq!(
            settings,
            BucketSettings {
                uniform_access: true,
                public_access_prevented: true,
                soft_delete_seconds: 604_800,
                aborts_incomplete_uploads: true,
            }
        );
    }
}
