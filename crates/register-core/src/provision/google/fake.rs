use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;

use super::api::{ApiError, BucketSettings, GoogleApi, Policy, ServiceAccount};
use crate::store::Secret;

pub(crate) const PROJECT: &str = "register-band-k3x9";
pub(crate) const BUCKET: &str = "register-band-k3x9";
pub(crate) const ADMIN: &str = "register-admin@register-band-k3x9.iam.gserviceaccount.com";

/// Google Cloud as far as the provisioner sees it: one project and one bucket.
#[derive(Debug)]
pub(crate) struct FakeGoogle(Mutex<State>);

#[derive(Debug)]
pub(crate) struct State {
    pub settings: BucketSettings,
    pub policy: Policy,
    pub policy_version: u64,
    /// Display names by email.
    pub accounts: BTreeMap<String, String>,
    pub keys_issued: u32,
    /// Policy writes that will be refused as if the new account were not
    /// visible yet, then as if someone else had changed the policy.
    pub invisible_writes: u32,
    pub conflicting_writes: u32,
    pub key_creation_fails: bool,
    /// The key in use may not read the bucket's settings, as with a member's key or a key
    /// Google no longer accepts.
    pub bucket_denied: bool,
    /// Rights the key in use lacks, as Google's permission names.
    pub withheld: Vec<&'static str>,
    /// The project's Resource Manager API is off, so the project cannot be asked.
    pub project_unanswered: bool,
    /// The project's answer leaves out the rights on accounts that the setup grants under a
    /// condition, as Google may.
    pub project_omits_account_rights: bool,
    /// Listing the project's accounts fails without an answer.
    pub list_fails: bool,
}

impl Default for FakeGoogle {
    fn default() -> Self {
        let admin_role = format!("projects/{PROJECT}/roles/registerBucket");
        let admin_access_role = format!("projects/{PROJECT}/roles/registerMemberAccess");
        Self(Mutex::new(State {
            settings: BucketSettings {
                uniform_access: true,
                public_access_prevented: true,
                soft_delete_seconds: 7 * 24 * 3600,
                aborts_incomplete_uploads: true,
            },
            policy: Policy {
                bindings: vec![
                    super::Binding {
                        role: admin_role,
                        members: vec![format!("serviceAccount:{ADMIN}")],
                        condition: None,
                    },
                    super::Binding {
                        role: admin_access_role,
                        members: vec![format!("serviceAccount:{ADMIN}")],
                        condition: Some(serde_json::json!({
                            "title": "Only the member role",
                            "expression": format!(
                                "api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly(['{MEMBER_ROLE}'])"
                            ),
                        })),
                    },
                ],
                etag: None,
            },
            policy_version: 0,
            accounts: BTreeMap::from([(ADMIN.to_owned(), "Register owner app".to_owned())]),
            keys_issued: 0,
            invisible_writes: 0,
            conflicting_writes: 0,
            key_creation_fails: false,
            bucket_denied: false,
            withheld: Vec::new(),
            project_unanswered: false,
            project_omits_account_rights: false,
            list_fails: false,
        }))
    }
}

impl FakeGoogle {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn held(&self, permissions: &[&str]) -> Vec<String> {
        let withheld = &self.state().withheld;
        (permissions.iter())
            .filter(|p| !withheld.contains(p))
            .map(ToString::to_string)
            .collect()
    }

    pub(crate) fn members_of(&self, role: &str) -> Vec<String> {
        self.state()
            .policy
            .bindings
            .iter()
            .filter(|b| b.role == role)
            .flat_map(|b| b.members.clone())
            .collect()
    }
}

pub(crate) const MEMBER_ROLE: &str = "projects/register-band-k3x9/roles/registerMemberFiles";

/// Who holds each role, whatever the binding's condition.
fn grants(policy: &Policy) -> BTreeMap<&str, BTreeSet<&str>> {
    let mut grants: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for binding in &policy.bindings {
        (grants.entry(binding.role.as_str()).or_default())
            .extend(binding.members.iter().map(String::as_str));
    }
    grants
}

pub(crate) fn key_file(email: &str) -> String {
    serde_json::json!({
        "type": "service_account",
        "project_id": PROJECT,
        "private_key_id": "0123456789abcdef",
        "private_key": "-----BEGIN PRIVATE KEY-----\nfake\n-----END PRIVATE KEY-----\n",
        "client_email": email,
        "token_uri": "https://oauth2.googleapis.com/token",
    })
    .to_string()
}

#[async_trait]
impl GoogleApi for FakeGoogle {
    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError> {
        assert_eq!(bucket, BUCKET);
        let state = self.state();
        if state.bucket_denied {
            return Err(ApiError::Denied);
        }
        Ok(state.settings.clone())
    }

    async fn bucket_policy(&self, bucket: &str) -> Result<Policy, ApiError> {
        assert_eq!(bucket, BUCKET);
        let state = self.state();
        Ok(Policy {
            etag: Some(state.policy_version.to_string()),
            ..state.policy.clone()
        })
    }

    async fn bucket_permissions(
        &self,
        bucket: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        assert_eq!(bucket, BUCKET);
        Ok(self.held(permissions))
    }

    async fn account_permissions(
        &self,
        project: &str,
        email: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        assert_eq!(project, PROJECT);
        if !self.state().accounts.contains_key(email) {
            return Err(ApiError::NotFound);
        }
        // The setup script's condition leaves the owner account itself out of these rights.
        let mut held = self.held(permissions);
        if email == ADMIN {
            held.retain(|p| {
                p != "iam.serviceAccounts.delete" && p != "iam.serviceAccountKeys.create"
            });
        }
        Ok(held)
    }

    async fn project_permissions(
        &self,
        project: &str,
        permissions: &[&str],
    ) -> Result<Vec<String>, ApiError> {
        assert_eq!(project, PROJECT);
        let state = self.state();
        if state.project_unanswered {
            return Err(ApiError::Denied);
        }
        let omits = state.project_omits_account_rights;
        drop(state);
        let mut held = self.held(permissions);
        if omits {
            held.retain(|p| {
                p != "iam.serviceAccounts.delete" && p != "iam.serviceAccountKeys.create"
            });
        }
        Ok(held)
    }

    async fn set_bucket_policy(&self, bucket: &str, policy: &Policy) -> Result<(), ApiError> {
        assert_eq!(bucket, BUCKET);
        let mut state = self.state();
        if state.invisible_writes > 0 {
            state.invisible_writes -= 1;
            return Err(ApiError::NotYetVisible);
        }
        if state.conflicting_writes > 0 {
            state.conflicting_writes -= 1;
            state.policy_version += 1;
        }
        if policy.etag.as_deref() != Some(&state.policy_version.to_string()) {
            return Err(ApiError::Conflict);
        }
        // The setup's condition on the owner key: a write may change who holds the member role
        // and nothing else.
        let (before, after) = (grants(&state.policy), grants(policy));
        let roles: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
        if roles
            .into_iter()
            .any(|role| role != MEMBER_ROLE && before.get(role) != after.get(role))
        {
            return Err(ApiError::Denied);
        }
        state.policy = Policy {
            etag: None,
            ..policy.clone()
        };
        state.policy_version += 1;
        Ok(())
    }

    async fn create_service_account(
        &self,
        project: &str,
        account_id: &str,
        display_name: &str,
    ) -> Result<ServiceAccount, ApiError> {
        assert_eq!(project, PROJECT);
        let valid_id = (6..=30).contains(&account_id.len())
            && account_id.starts_with(|c: char| c.is_ascii_lowercase())
            && account_id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !account_id.ends_with('-');
        if !valid_id || display_name.len() > 100 {
            return Err(ApiError::Failed {
                status: 400,
                message: "invalid argument".into(),
            });
        }
        let email = format!("{account_id}@{PROJECT}.iam.gserviceaccount.com");
        let mut state = self.state();
        if state.accounts.contains_key(&email) {
            return Err(ApiError::Conflict);
        }
        state
            .accounts
            .insert(email.clone(), display_name.to_owned());
        Ok(ServiceAccount {
            email,
            display_name: display_name.to_owned(),
        })
    }

    async fn service_accounts(&self, project: &str) -> Result<Vec<ServiceAccount>, ApiError> {
        assert_eq!(project, PROJECT);
        let state = self.state();
        if state.withheld.contains(&"iam.serviceAccounts.list") {
            return Err(ApiError::Denied);
        }
        if state.list_fails {
            return Err(ApiError::Failed {
                status: 503,
                message: "unavailable".into(),
            });
        }
        Ok(state
            .accounts
            .iter()
            .map(|(email, display_name)| ServiceAccount {
                email: email.clone(),
                display_name: display_name.clone(),
            })
            .collect())
    }

    async fn delete_service_account(&self, project: &str, email: &str) -> Result<(), ApiError> {
        assert_eq!(project, PROJECT);
        match self.state().accounts.remove(email) {
            Some(_) => Ok(()),
            None => Err(ApiError::NotFound),
        }
    }

    async fn create_key(&self, project: &str, email: &str) -> Result<Secret, ApiError> {
        assert_eq!(project, PROJECT);
        let mut state = self.state();
        if state.key_creation_fails {
            return Err(ApiError::Failed {
                status: 400,
                message: "key creation is disabled for this project".into(),
            });
        }
        if !state.accounts.contains_key(email) {
            return Err(ApiError::NotFound);
        }
        state.keys_issued += 1;
        Ok(Secret::new(key_file(email)))
    }
}
