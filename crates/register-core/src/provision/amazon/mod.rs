//! Amazon S3. The setup in `setup/amazon/`, run in the owner's CloudShell, names everything of a
//! register after its bucket: under the IAM path `/<bucket>/`, each member is a user
//! `m-<member id>` in `/<bucket>/members/` and the group `<bucket>-members`, whose policy
//! `<bucket>-member-files` is also every member's permissions boundary. Each of the owner's
//! devices is a user in `/<bucket>/owners/` and the group `<bucket>-owners`.

mod api;
mod http;
mod member_user;

use std::future::Future;
use std::time::Duration;

use async_trait::async_trait;
use data_encoding::BASE64URL_NOPAD;
use ulid::Ulid;

pub use api::{AmazonApi, ApiError, BucketSettings, Caller, Decision, NewUser, User};
pub use http::HttpAmazonApi;
use member_user::{MEMBER_USER_PREFIX, user_name};

use super::{
    BucketProblem, Ended, EndingTakesEffect, MemberAccess, MemberRights, OwnerAccessMode,
    OwnerDevice, OwnerDevices, ProvisionError, Provisioner,
};
use crate::access::is_valid_name;
use crate::model::{Author, MemberId};
use crate::store::Credential;
use crate::timestamp::Timestamp;

/// The owner's own CloudShell terminal, signed in as them.
pub const CLOUD_SHELL_URL: &str = "https://console.aws.amazon.com/cloudshell/home";

const SETUP_SCRIPT: &str = include_str!("../../../../../setup/amazon/setup.sh");

/// One line for the owner to paste into [`CLOUD_SHELL_URL`]. It carries the setup script itself,
/// so nothing is downloaded and the script always matches this version of the app.
pub fn setup_command() -> String {
    super::setup_command(SETUP_SCRIPT)
}

/// The command for [`CLOUD_SHELL_URL`] that prints a setup code with fresh owner access to the
/// storage with `bucket`: for one more computer, or replacing it on every computer. Without
/// `bucket`, the script asks which of the account's registers. `None` for a name the setup could
/// not have made, which must not reach a shell.
pub fn owner_access_command(mode: OwnerAccessMode, bucket: Option<&str>) -> Option<String> {
    let option = match mode {
        OwnerAccessMode::AddOne => "--add-device",
        OwnerAccessMode::ReplaceAll => "--replace-owner-access",
    };
    let command = format!("{} {option}", setup_command());
    match bucket {
        None => Some(command),
        Some(bucket) => is_register_bucket(bucket).then(|| format!("{command} {bucket}")),
    }
}

/// The option that names the computer the setup command gives owner access, encoded so that
/// nothing of the name reaches the shell. `None` for a name Register would not accept.
pub fn name_option(name: &str) -> Option<String> {
    (name.len() <= NAME_MAX_BYTES && is_valid_name(name))
        .then(|| format!("--name {}", BASE64URL_NOPAD.encode(name.as_bytes())))
}

/// The bucket names the setup makes: `register-` and lowercase letters and digits.
fn is_register_bucket(bucket: &str) -> bool {
    bucket.strip_prefix("register-").is_some_and(|suffix| {
        (6..=40).contains(&suffix.len())
            && (suffix.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// The member's name, base64url without padding: tag values allow too few characters for names.
const NAME_TAG: &str = "register-name";
const NAME_MAX_BYTES: usize = 100;

/// An owner identity without a key that is younger than this may be a computer the terminal is
/// adding right now, so it is left alone.
const LEFTOVER_AGE: Duration = Duration::from_secs(10 * 60);

/// Backoff for a newly created user or a throttled policy simulation.
#[derive(Clone, Copy, Debug)]
pub struct Retry {
    pub attempts: u32,
    pub first_delay: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            attempts: 6,
            first_delay: Duration::from_secs(1),
        }
    }
}

#[derive(Debug)]
pub struct AmazonProvisioner<A> {
    api: A,
    bucket: String,
    retry: Retry,
    /// The id of the key in use, where known.
    own_key: Option<String>,
}

impl AmazonProvisioner<HttpAmazonApi> {
    /// `access_key_id` and `secret` are the key of one of the owner's devices.
    pub fn connect(
        bucket: &str,
        region: &str,
        access_key_id: &str,
        secret: &crate::store::Secret,
    ) -> Result<Self, ProvisionError> {
        let api = HttpAmazonApi::new(region, access_key_id, secret)?;
        Ok(Self {
            own_key: Some(access_key_id.to_owned()),
            ..Self::new(api, bucket.to_owned(), Retry::default())
        })
    }
}

impl<A: AmazonApi> AmazonProvisioner<A> {
    pub fn new(api: A, bucket: String, retry: Retry) -> Self {
        Self {
            api,
            bucket,
            retry,
            own_key: None,
        }
    }

    fn members_path(&self) -> String {
        format!("/{}/members/", self.bucket)
    }

    fn members_group(&self) -> String {
        format!("{}-members", self.bucket)
    }

    fn owners_path(&self) -> String {
        format!("/{}/owners/", self.bucket)
    }

    fn owners_group(&self) -> String {
        format!("{}-owners", self.bucket)
    }

    /// The owner identity the key in use belongs to.
    fn this_device(&self, caller: &Caller) -> Option<String> {
        let (_, path) = caller.arn.split_once(":user")?;
        let name = path.strip_prefix(&self.owners_path())?;
        (!name.contains('/')).then(|| name.to_owned())
    }

    /// The users of the owners group in the owners path: the provider's own list, which nothing
    /// a member can write changes.
    async fn owner_users(&self) -> Result<Vec<User>, ApiError> {
        let path = self.owners_path();
        let users = self.api.group_users(&self.owners_group()).await?;
        Ok(users.into_iter().filter(|user| user.path == path).collect())
    }

    async fn list_or_clean_up_owner(
        &self,
        user: &User,
        this_computer: bool,
        now: Timestamp,
    ) -> Result<bool, ApiError> {
        match self.api.access_keys(&user.name).await {
            Err(ApiError::NotFound) => return Ok(false),
            Err(error) => return Err(error),
            Ok(keys) if !keys.is_empty() => return Ok(true),
            Ok(_) => {}
        }
        let age = user.created.and_then(|created| now.since(created));
        if this_computer || age.is_none_or(|age| age <= LEFTOVER_AGE) {
            return Ok(false);
        }

        // Recheck before touching the group. Listing must never revoke a key.
        let Ok(keys) = self.api.access_keys(&user.name).await else {
            return Ok(false);
        };
        if !keys.is_empty() {
            return Ok(true);
        }
        if self
            .api
            .remove_user_from_group(&self.owners_group(), &user.name)
            .await
            .is_ok()
        {
            let _ = self.api.delete_user(&user.name).await;
        }
        Ok(false)
    }

    fn member_policy(&self, account: &str) -> String {
        format!(
            "arn:aws:iam::{account}:policy/{bucket}/{bucket}-member-files",
            bucket = self.bucket
        )
    }

    async fn retrying<T, F, Fut>(
        &self,
        retry: fn(&ApiError) -> bool,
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
                Err(e) if retry(&e) && attempt < self.retry.attempts => {
                    tokio::time::sleep(delay).await;
                    delay *= 2;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    async fn join_and_issue_key(&self, user: &str) -> Result<Credential, ApiError> {
        let group = self.members_group();
        let not_visible = |err: &ApiError| matches!(err, ApiError::NotFound);
        self.retrying(not_visible, || self.api.add_user_to_group(&group, user))
            .await?;
        let (access_key_id, secret) = self
            .retrying(not_visible, || self.api.create_access_key(user))
            .await?;
        Ok(Credential::S3AccessKey {
            access_key_id,
            secret_access_key: secret,
        })
    }

    /// Keys first, so that access ends at the first step; the user stays listed until it is out
    /// of the group, so calling this again finishes a removal that stopped part-way.
    async fn remove_user(&self, user: &str, group: &str) -> Result<(), ApiError> {
        for key in absent_as_empty(self.api.access_keys(user).await)? {
            absent_as_done(self.api.delete_access_key(user, &key).await)?;
        }
        absent_as_done(self.api.remove_user_from_group(group, user).await)?;
        absent_as_done(self.api.delete_user(user).await)
    }
}

fn absent_as_done(result: Result<(), ApiError>) -> Result<(), ApiError> {
    match result {
        Err(ApiError::NotFound) => Ok(()),
        other => other,
    }
}

fn absent_as_empty<T>(result: Result<Vec<T>, ApiError>) -> Result<Vec<T>, ApiError> {
    match result {
        Err(ApiError::NotFound) => Ok(Vec::new()),
        other => other,
    }
}

fn member_of(user: &str) -> Option<MemberId> {
    let id = user.strip_prefix(MEMBER_USER_PREFIX)?;
    Ulid::from_string(&id.to_ascii_uppercase())
        .ok()
        .map(MemberId)
}

fn name_tag(name: &str) -> String {
    let mut end = name.len().min(NAME_MAX_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    BASE64URL_NOPAD.encode(&name.as_bytes()[..end])
}

/// The name a member was given, or nothing for a tag the app would not have written.
fn name_of(tags: &[(String, String)]) -> Option<String> {
    let (_, value) = tags.iter().find(|(key, _)| key == NAME_TAG)?;
    let bytes = BASE64URL_NOPAD.decode(value.as_bytes()).ok()?;
    String::from_utf8(bytes).ok()
}

#[async_trait]
impl<A: AmazonApi> Provisioner for AmazonProvisioner<A> {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        let settings = self.api.bucket(&self.bucket).await?;
        let checks = [
            (settings.owner_enforced, BucketProblem::PerFileAccessRules),
            (
                settings.public_access_blocked,
                BucketProblem::PublicAccessPossible,
            ),
            (settings.versioning, BucketProblem::NoDeletedFileRetention),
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

    /// Asks IAM's policy simulator, which changes nothing, whether the key's own identity may
    /// invite, list and remove members. The simulator weighs the setup's conditions, so its answer is
    /// final; a key that may not ask it leaves the rights unconfirmed.
    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        let caller = self.api.caller().await?;
        let member = format!(
            "arn:aws:iam::{}:user{}m-check",
            caller.account,
            self.members_path()
        );
        let group = format!(
            "arn:aws:iam::{}:group/{}/{}",
            caller.account,
            self.bucket,
            self.members_group()
        );
        let boundary = self.member_policy(&caller.account);
        let member_actions = [
            "iam:TagUser",
            "iam:ListUserTags",
            "iam:CreateAccessKey",
            "iam:ListAccessKeys",
            "iam:DeleteAccessKey",
            "iam:DeleteUser",
        ];
        let group_actions = [
            "iam:AddUserToGroup",
            "iam:RemoveUserFromGroup",
            "iam:GetGroup",
        ];
        let questions = [
            (
                ["iam:CreateUser"].as_slice(),
                &member,
                Some(boundary.as_str()),
            ),
            (member_actions.as_slice(), &member, None),
            (group_actions.as_slice(), &group, None),
        ];
        for (actions, resource, boundary) in questions {
            let simulate = || self.api.simulate(&caller.arn, actions, resource, boundary);
            match self.retrying(ApiError::throttled, simulate).await {
                Ok(Decision::Allowed) => {}
                Ok(Decision::Denied) => return Err(ProvisionError::PermissionDenied),
                Err(ApiError::Denied) => return Ok(MemberRights::Unconfirmed),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(MemberRights::Confirmed)
    }

    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        let account = self.api.caller().await?.account;
        let name = user_name(member.id);
        let tag = name_tag(&member.name);
        self.api
            .create_user(&NewUser {
                name: &name,
                path: &self.members_path(),
                boundary: &self.member_policy(&account),
                tags: &[(NAME_TAG, &tag)],
            })
            .await?;
        match self.join_and_issue_key(&name).await {
            Ok(credential) => Ok(credential),
            Err(e) => {
                // Best effort: the error that matters to the owner is `e`.
                let _ = self.remove_user(&name, &self.members_group()).await;
                Err(e.into())
            }
        }
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        let path = self.members_path();
        let mut members = Vec::new();
        for user in self.api.group_users(&self.members_group()).await? {
            let Some(member) = member_of(&user.name).filter(|_| user.path == path) else {
                continue;
            };
            let tags = absent_as_empty(self.api.user_tags(&user.name).await)?;
            members.push(MemberAccess {
                member,
                name: name_of(&tags).unwrap_or_default(),
            });
        }
        Ok(members)
    }

    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError> {
        Ok(self
            .remove_user(&user_name(member), &self.members_group())
            .await?)
    }

    async fn owner_devices(&self) -> Result<OwnerDevices, ProvisionError> {
        let this = self.this_device(&self.api.caller().await?);
        let now = Timestamp::now();
        let mut devices = Vec::new();
        for user in self.owner_users().await? {
            let this_computer = this.as_deref() == Some(user.name.as_str());
            if !self
                .list_or_clean_up_owner(&user, this_computer, now)
                .await?
            {
                continue;
            }
            let tags = absent_as_empty(self.api.user_tags(&user.name).await)?;
            devices.push(OwnerDevice {
                this_computer,
                name: name_of(&tags),
                added: user.created,
                id: user.name,
            });
        }
        Ok(OwnerDevices {
            devices,
            ending_takes_effect: EndingTakesEffect::WithinAMinute,
        })
    }

    /// Another computer loses its keys, then its place in the owners group, then its identity.
    /// This computer only deletes its own keys, the key in use last: after that it can do
    /// nothing more, and its identity is tidied away later from another computer.
    async fn end_owner_device(&self, device: &str) -> Result<Ended, ProvisionError> {
        let this = self.this_device(&self.api.caller().await?);
        if !(self.owner_users().await?)
            .iter()
            .any(|user| user.name == device)
        {
            return Err(ProvisionError::UnknownDevice);
        }
        if this.as_deref() != Some(device) {
            self.remove_user(device, &self.owners_group()).await?;
            return Ok(Ended::AnotherComputer);
        }
        let mut keys = absent_as_empty(self.api.access_keys(device).await)?;
        keys.sort_by_key(|key| Some(key) == self.own_key.as_ref());
        for key in keys {
            absent_as_done(self.api.delete_access_key(device, &key).await)?;
        }
        Ok(Ended::ThisComputer)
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
