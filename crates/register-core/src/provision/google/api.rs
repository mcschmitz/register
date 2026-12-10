use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::store::Secret;

/// The Cloud Storage and IAM calls the provisioner makes, one per REST
/// method.
#[async_trait]
pub trait GoogleApi: Send + Sync {
    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError>;

    async fn bucket_policy(&self, bucket: &str) -> Result<Policy, ApiError>;

    /// Which of `permissions` the caller holds on the bucket.
    async fn bucket_permissions(
        &self,
        bucket: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError>;

    /// Which of `permissions` the caller holds on the service account `email`.
    async fn account_permissions(
        &self,
        project: &str,
        email: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError>;

    /// Which of `permissions` the caller holds on the project. Needs the project's Resource
    /// Manager API.
    async fn project_permissions(
        &self,
        project: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError>;

    /// Fails with [`ApiError::Conflict`] when the policy changed since it was
    /// read, and with [`ApiError::NotYetVisible`] when it names a service
    /// account that was created moments ago.
    async fn set_bucket_policy(&self, bucket: &str, policy: &Policy) -> Result<(), ApiError>;

    async fn create_service_account(
        &self,
        project: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<ServiceAccount, ApiError>;

    async fn service_accounts(&self, project: &str) -> Result<Vec<ServiceAccount>, ApiError>;

    async fn delete_service_account(&self, project: &str, email: &str) -> Result<(), ApiError>;

    /// A new key for the account, as the JSON key file Google issues.
    async fn create_key(&self, project: &str, email: &str) -> Result<Secret, ApiError>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BucketSettings {
    pub uniform_access: bool,
    pub public_access_prevented: bool,
    pub soft_delete_seconds: u64,
    pub aborts_incomplete_uploads: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceAccount {
    pub email: String,
    pub display_name: String,
}

/// A bucket's IAM policy in the JSON API's form.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    #[serde(default)]
    pub bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub role: String,
    #[serde(default)]
    pub members: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<serde_json::Value>,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("not found")]
    NotFound,
    #[error("changed by someone else in the meantime")]
    Conflict,
    #[error("permission denied")]
    Denied,
    #[error("a service account created moments ago is not visible yet")]
    NotYetVisible,
    #[error("Google Cloud could not be reached")]
    Unreachable(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("Google Cloud answered {status}: {message}")]
    Failed { status: u16, message: String },
}
