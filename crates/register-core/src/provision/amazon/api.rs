use async_trait::async_trait;

use crate::store::Secret;
use crate::timestamp::Timestamp;

/// The calls the provisioner makes to Amazon's account service (IAM), its token service (STS)
/// and the bucket's settings, one per request except [`AmazonApi::bucket`].
#[async_trait]
pub trait AmazonApi: Send + Sync {
    /// Who the key in use belongs to.
    async fn caller(&self) -> Result<Caller, ApiError>;

    /// The bucket's settings the setup makes, read with one request each.
    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError>;

    /// What IAM's policy simulator decides for all `actions` on `resource` by the identity
    /// `principal`'s own policies, with `boundary` as the permissions boundary a new user is
    /// given. Changes nothing.
    async fn simulate(
        &self,
        principal: &str,
        actions: &[&str],
        resource: &str,
        boundary: Option<&str>,
    ) -> Result<Decision, ApiError>;

    /// Fails with [`ApiError::Exists`] when a user of that name exists.
    async fn create_user(&self, user: &NewUser<'_>) -> Result<(), ApiError>;

    /// Fails with [`ApiError::NotFound`] while a user created moments ago is not visible yet.
    async fn add_user_to_group(&self, group: &str, user: &str) -> Result<(), ApiError>;

    async fn remove_user_from_group(&self, group: &str, user: &str) -> Result<(), ApiError>;

    /// The users in `group`.
    async fn group_users(&self, group: &str) -> Result<Vec<User>, ApiError>;

    async fn user_tags(&self, user: &str) -> Result<Vec<(String, String)>, ApiError>;

    /// A new access key for `user`: its id and secret.
    async fn create_access_key(&self, user: &str) -> Result<(String, Secret), ApiError>;

    /// The ids of `user`'s access keys.
    async fn access_keys(&self, user: &str) -> Result<Vec<String>, ApiError>;

    async fn delete_access_key(&self, user: &str, key_id: &str) -> Result<(), ApiError>;

    /// Fails with [`ApiError::Conflict`] while the user still has keys or a group.
    async fn delete_user(&self, user: &str) -> Result<(), ApiError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub account: String,
    pub arn: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BucketSettings {
    pub versioning: bool,
    /// All four of the bucket's public access blocks.
    pub public_access_blocked: bool,
    /// Object ownership "bucket owner enforced": no access rules file by file.
    pub owner_enforced: bool,
    pub aborts_incomplete_uploads: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewUser<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub boundary: &'a str,
    pub tags: &'a [(&'a str, &'a str)],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    pub name: String,
    pub path: String,
    pub created: Option<Timestamp>,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("not found")]
    NotFound,
    #[error("already exists")]
    Exists,
    #[error("still in use")]
    Conflict,
    #[error("permission denied")]
    Denied,
    #[error("Amazon Web Services could not be reached")]
    Unreachable(#[source] Box<dyn std::error::Error + Send + Sync>),
    #[error("Amazon Web Services answered {status}: {code}")]
    Failed { status: u16, code: String },
}

impl ApiError {
    pub fn throttled(&self) -> bool {
        matches!(self, Self::Failed { status, code }
            if *status == 429 || matches!(code.as_str(), "Throttling" | "ThrottlingException"))
    }
}
