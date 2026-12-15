//! Google Cloud Storage. The setup script in `setup/google/`, run in the
//! owner's Cloud Shell, makes a project that holds only the register's bucket
//! and its service accounts. Each member is a service account named
//! `m-<member id>` holding the setup script's role `registerMemberFiles` on the bucket.

mod api;
mod http;

use std::future::Future;
use std::time::Duration;

use async_trait::async_trait;
use data_encoding::BASE64;
use serde::Deserialize;
use ulid::Ulid;

pub use api::{ApiError, Binding, BucketSettings, GoogleApi, Policy, ServiceAccount};
pub use http::HttpGoogleApi;

use super::setup::is_bucket_name;
use super::{BucketProblem, MemberAccess, MemberRights, ProvisionError, Provisioner};
use crate::model::{Author, MemberId};
use crate::store::{Credential, Secret};

/// The owner's own Cloud Shell terminal, signed in as them. Opening a
/// repository there instead would start a session without their credentials
/// unless they chose to trust it.
pub const CLOUD_SHELL_URL: &str = "https://shell.cloud.google.com/?show=terminal";

const SETUP_SCRIPT: &str = include_str!("../../../../../setup/google/setup.sh");

/// One line for the owner to paste into [`CLOUD_SHELL_URL`]. It carries the
/// setup script itself, so nothing is downloaded and the script always
/// matches this version of the app.
pub fn setup_command() -> String {
    format!(
        "bash -c \"$(echo {} | base64 -d)\" register-setup",
        BASE64.encode(SETUP_SCRIPT.as_bytes())
    )
}

/// The command for [`CLOUD_SHELL_URL`] that removes every key of the owner account of the setup
/// script's project with `bucket`, gives it one new key and prints a setup code with it. Without
/// a bucket the script finds the owner's Register storage itself. `None` for a name the setup
/// script would not have made, which must not reach a shell.
pub fn replace_owner_key_command(bucket: Option<&str>) -> Option<String> {
    let command = format!("{} --replace-owner-key", setup_command());
    match bucket {
        None => Some(command),
        Some(bucket) => is_bucket_name(bucket).then(|| format!("{command} {bucket}")),
    }
}

const MEMBER_ACCOUNT_PREFIX: &str = "m-";
/// Made by the setup script in the owner's project: read, list, create and delete objects.
const MEMBER_ROLE: &str = "registerMemberFiles";
/// What inviting, listing and removing members needs, from the setup script's roles: on the
/// bucket, on member accounts, and on the project, which alone can answer for creating and
/// listing accounts.
const BUCKET_PERMISSIONS: &[&str] = &[
    "storage.buckets.getIamPolicy",
    "storage.buckets.setIamPolicy",
];
const ACCOUNT_PERMISSIONS: &[&str] = &[
    "iam.serviceAccounts.delete",
    "iam.serviceAccountKeys.create",
];
const PROJECT_PERMISSIONS: &[&str] = &["iam.serviceAccounts.create", "iam.serviceAccounts.list"];
/// Granted by the setup script only under a condition: on every account but the owner account
/// itself, and on the bucket only for the member role. Google's answer may leave such a right out
/// although the key holds it, so a missing one leaves the rights unconfirmed instead of refusing.
const CONDITIONAL_PERMISSIONS: &[&str] = &[
    "storage.buckets.setIamPolicy",
    "iam.serviceAccounts.delete",
    "iam.serviceAccountKeys.create",
];
const DISPLAY_NAME_MAX_BYTES: usize = 100;

/// How long to wait out Google's eventual consistency: a new service account
/// can take a minute to be usable, and the policy can change between reading
/// and writing it.
#[derive(Clone, Copy, Debug)]
pub struct Retry {
    pub attempts: u32,
    pub first_delay: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 7,
            first_delay: Duration::from_secs(1),
        }
    }
}

#[derive(Debug)]
pub struct GoogleProvisioner<A> {
    api: A,
    project: String,
    bucket: String,
    retry: Retry,
}

impl GoogleProvisioner<HttpGoogleApi> {
    /// `key` is the admin service account's key file; its project is the
    /// one the setup script created.
    pub fn connect(bucket: &str, key: &Secret) -> Result<Self, ProvisionError> {
        #[derive(Deserialize)]
        struct KeyAccount {
            project_id: String,
        }
        let account = serde_json::from_str::<KeyAccount>(key.expose())
            .map_err(|_| ProvisionError::InvalidCredential)?;
        let api = HttpGoogleApi::new(bucket, key)?;
        Ok(Self::new(
            api,
            account.project_id,
            bucket.to_owned(),
            Retry::default(),
        ))
    }
}

impl<A: GoogleApi> GoogleProvisioner<A> {
    pub fn new(api: A, project: String, bucket: String, retry: Retry) -> Self {
        Self {
            api,
            project,
            bucket,
            retry,
        }
    }

    fn email(&self, member: MemberId) -> String {
        format!(
            "{}@{}.iam.gserviceaccount.com",
            account_id(member),
            self.project
        )
    }

    async fn retrying<T, F, Fut>(
        &self,
        transient: fn(&ApiError) -> bool,
        mut call: F,
    ) -> Result<T, ApiError>
    where
        F: FnMut() -> Fut + Send,
        Fut: Future<Output = Result<T, ApiError>> + Send,
    {
        let mut delay = self.retry.first_delay;
        let mut attempt = 1;
        loop {
            match call().await {
                Err(e) if transient(&e) && attempt < self.retry.attempts => {
                    tokio::time::sleep(delay).await;
                    delay *= 2;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    /// Reads, edits and writes the bucket's policy until no one else changed
    /// it in between. `edit` returns whether it changed anything.
    async fn edit_policy(
        &self,
        edit: impl Fn(&mut Policy) -> bool + Send + Sync,
    ) -> Result<(), ApiError> {
        let transient = |e: &ApiError| matches!(e, ApiError::Conflict | ApiError::NotYetVisible);
        self.retrying(transient, || async {
            let mut policy = self.api.bucket_policy(&self.bucket).await?;
            if edit(&mut policy) {
                self.api.set_bucket_policy(&self.bucket, &policy).await?;
            }
            Ok(())
        })
        .await
    }

    /// Takes the account out of the member role only: the setup lets the owner key change nothing
    /// else in the policy, so a write that also touched another role would be refused whole.
    async fn remove_from_policy(&self, email: &str) -> Result<(), ApiError> {
        let principal = format!("serviceAccount:{email}");
        let deleted = format!("deleted:serviceAccount:{email}?");
        let role = self.member_role();
        self.edit_policy(|policy| {
            let mut changed = false;
            for binding in policy.bindings.iter_mut().filter(|b| b.role == role) {
                let before = binding.members.len();
                binding
                    .members
                    .retain(|m| *m != principal && !m.starts_with(&deleted));
                changed |= binding.members.len() != before;
            }
            policy
                .bindings
                .retain(|b| b.role != role || !b.members.is_empty());
            changed
        })
        .await
    }

    fn member_role(&self) -> String {
        format!("projects/{}/roles/{MEMBER_ROLE}", self.project)
    }

    async fn grant_and_issue_key(&self, email: &str) -> Result<Secret, ApiError> {
        let principal = format!("serviceAccount:{email}");
        let role = self.member_role();
        self.edit_policy(|policy| grant(policy, &role, &principal))
            .await?;
        let transient = |e: &ApiError| matches!(e, ApiError::NotFound);
        self.retrying(transient, || self.api.create_key(&self.project, email))
            .await
    }

    async fn delete_account(&self, email: &str) -> Result<(), ApiError> {
        match self.api.delete_service_account(&self.project, email).await {
            Err(ApiError::NotFound) => Ok(()),
            other => other,
        }
    }
}

fn account_id(member: MemberId) -> String {
    format!(
        "{MEMBER_ACCOUNT_PREFIX}{}",
        member.0.to_string().to_ascii_lowercase()
    )
}

fn member_of(account: &ServiceAccount) -> Option<MemberId> {
    let (account_id, _) = account.email.split_once('@')?;
    let id = account_id.strip_prefix(MEMBER_ACCOUNT_PREFIX)?;
    Ulid::from_string(&id.to_ascii_uppercase())
        .ok()
        .map(MemberId)
}

fn grant(policy: &mut Policy, role: &str, principal: &str) -> bool {
    let binding = match policy
        .bindings
        .iter_mut()
        .position(|b| b.role == role && b.condition.is_none())
    {
        Some(index) => &mut policy.bindings[index],
        None => {
            policy.bindings.push(Binding {
                role: role.to_owned(),
                members: Vec::new(),
                condition: None,
            });
            policy.bindings.last_mut().expect("just pushed")
        }
    };
    if binding.members.iter().any(|m| m == principal) {
        return false;
    }
    binding.members.push(principal.to_owned());
    true
}

fn display_name(name: &str) -> &str {
    let mut end = name.len().min(DISPLAY_NAME_MAX_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

#[async_trait]
impl<A: GoogleApi> Provisioner for GoogleProvisioner<A> {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        let settings = self.api.bucket(&self.bucket).await?;
        let checks = [
            (settings.uniform_access, BucketProblem::PerFileAccessRules),
            (
                settings.public_access_prevented,
                BucketProblem::PublicAccessPossible,
            ),
            (
                settings.soft_delete_seconds > 0,
                BucketProblem::NoDeletedFileRetention,
            ),
            (
                settings.aborts_incomplete_uploads,
                BucketProblem::NoCleanupOfInterruptedUploads,
            ),
        ];
        Ok(checks
            .into_iter()
            .filter(|(ok, _)| !ok)
            .map(|(_, problem)| problem)
            .collect())
    }

    /// Asks Google which of the needed rights the key holds, which changes nothing. The rights on
    /// accounts are asked on a member account, since the owner account itself is left out of
    /// them; without members, the project answers for its accounts. A question Google does not
    /// answer, as when the project's Resource Manager API is off, or an answer without a right
    /// the setup grants under a condition, leaves the rights unconfirmed.
    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        // A list that fails leaves the account rights unasked, not answered by the project.
        let on_accounts = match self.api.service_accounts(&self.project).await {
            Ok(accounts) => match accounts.into_iter().find(|a| member_of(a).is_some()) {
                Some(account) => {
                    (self.api)
                        .account_permissions(&self.project, &account.email, ACCOUNT_PERMISSIONS)
                        .await
                }
                None => {
                    (self.api)
                        .project_permissions(&self.project, ACCOUNT_PERMISSIONS)
                        .await
                }
            },
            Err(e) => Err(e),
        };
        let answers = [
            (
                BUCKET_PERMISSIONS,
                (self.api)
                    .bucket_permissions(&self.bucket, BUCKET_PERMISSIONS)
                    .await,
            ),
            (ACCOUNT_PERMISSIONS, on_accounts),
            (
                PROJECT_PERMISSIONS,
                (self.api)
                    .project_permissions(&self.project, PROJECT_PERMISSIONS)
                    .await,
            ),
        ];
        let mut rights = MemberRights::Confirmed;
        for (needed, answer) in answers {
            let Ok(held) = answer else {
                rights = MemberRights::Unconfirmed;
                continue;
            };
            let missing = needed.iter().filter(|p| !held.iter().any(|h| h == *p));
            for permission in missing {
                if !CONDITIONAL_PERMISSIONS.contains(permission) {
                    return Err(ProvisionError::PermissionDenied);
                }
                rights = MemberRights::Unconfirmed;
            }
        }
        Ok(rights)
    }

    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        let account = self
            .api
            .create_service_account(
                &self.project,
                &account_id(member.id),
                display_name(&member.name),
            )
            .await?;
        match self.grant_and_issue_key(&account.email).await {
            Ok(key) => Ok(Credential::GcsServiceAccountKey(key)),
            Err(e) => {
                // Best effort: the error that matters to the owner is `e`.
                let _ = self.remove_from_policy(&account.email).await;
                let _ = self.delete_account(&account.email).await;
                Err(e.into())
            }
        }
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        let accounts = self.api.service_accounts(&self.project).await?;
        Ok(accounts
            .iter()
            .filter_map(|account| {
                Some(MemberAccess {
                    member: member_of(account)?,
                    name: account.display_name.clone(),
                })
            })
            .collect())
    }

    /// Takes the account out of the member role first, so that a failure part-way leaves it
    /// without a member's access; a role someone else gave the account stays until the account
    /// is deleted, which calling this again finishes.
    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError> {
        let email = self.email(member);
        self.remove_from_policy(&email).await?;
        self.delete_account(&email).await?;
        Ok(())
    }
}

impl From<ApiError> for ProvisionError {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Denied => Self::PermissionDenied,
            ApiError::Unreachable(source) => Self::Unreachable(source),
            other => Self::Provider(Box::new(other)),
        }
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
