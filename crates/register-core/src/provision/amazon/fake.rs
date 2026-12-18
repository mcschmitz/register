use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;

use super::api::{AmazonApi, ApiError, BucketSettings, Caller, Decision, NewUser, User};
use crate::store::Secret;
use crate::timestamp::Timestamp;

pub(crate) const BUCKET: &str = "register-k3x9q2mzab";
pub(crate) const ACCOUNT: &str = "111122223333";
pub(crate) const OWNER: &str =
    "arn:aws:iam::111122223333:user/register-k3x9q2mzab/owners/o-01jf0000000000000000000000";

/// Amazon as far as the provisioner sees it: one account, one register's bucket and groups.
#[derive(Debug)]
pub(crate) struct FakeAmazon(Mutex<State>);

#[derive(Debug, Default)]
pub(crate) struct State {
    pub settings: BucketSettings,
    pub users: BTreeMap<String, FakeUser>,
    /// Members of each group, by group name.
    pub groups: BTreeMap<String, BTreeSet<String>>,
    pub keys_issued: u32,
    /// Group additions refused as if the user created moments ago were not visible yet.
    pub invisible_users: u32,
    pub key_creation_fails: bool,
    /// Actions the simulator says the owner device may not do.
    pub withheld: Vec<&'static str>,
    pub simulations: VecDeque<Result<(), ApiError>>,
    pub simulation_calls: usize,
    /// What the simulator was asked: action, resource and boundary.
    pub asked: Vec<(String, String, Option<String>)>,
    /// Answers before access_keys sees the user's actual keys.
    pub key_reads: VecDeque<Result<Vec<String>, ApiError>>,
    /// Attempts to delete a key or user or remove a group membership.
    pub removal_attempts: usize,
    /// Every key deleted, in order.
    pub deleted_keys: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FakeUser {
    pub path: String,
    pub boundary: String,
    pub tags: Vec<(String, String)>,
    pub keys: Vec<String>,
    pub created: Option<Timestamp>,
}

impl Default for FakeAmazon {
    fn default() -> Self {
        Self(Mutex::new(State {
            settings: BucketSettings {
                versioning: true,
                public_access_blocked: true,
                owner_enforced: true,
                aborts_incomplete_uploads: true,
            },
            groups: BTreeMap::from([
                (format!("{BUCKET}-members"), BTreeSet::new()),
                (format!("{BUCKET}-owners"), BTreeSet::new()),
            ]),
            ..State::default()
        }))
    }
}

impl FakeAmazon {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}

#[async_trait]
impl AmazonApi for FakeAmazon {
    async fn caller(&self) -> Result<Caller, ApiError> {
        Ok(Caller {
            account: ACCOUNT.into(),
            arn: OWNER.into(),
        })
    }

    async fn bucket(&self, bucket: &str) -> Result<BucketSettings, ApiError> {
        assert_eq!(bucket, BUCKET);
        Ok(self.state().settings.clone())
    }

    async fn simulate(
        &self,
        principal: &str,
        actions: &[&str],
        resource: &str,
        boundary: Option<&str>,
    ) -> Result<Decision, ApiError> {
        assert_eq!(principal, OWNER);
        let mut state = self.state();
        state.simulation_calls += 1;
        if let Some(result) = state.simulations.pop_front() {
            result?;
        }
        state.asked.extend(
            actions
                .iter()
                .map(|&action| (action.into(), resource.into(), boundary.map(Into::into))),
        );
        Ok(if actions.iter().any(|a| state.withheld.contains(a)) {
            Decision::Denied
        } else {
            Decision::Allowed
        })
    }

    async fn create_user(&self, user: &NewUser<'_>) -> Result<(), ApiError> {
        let mut state = self.state();
        if state.users.contains_key(user.name) {
            return Err(ApiError::Exists);
        }
        let tags = (user.tags.iter())
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        state.users.insert(
            user.name.into(),
            FakeUser {
                path: user.path.into(),
                boundary: user.boundary.into(),
                tags,
                keys: Vec::new(),
                created: Some(Timestamp::now()),
            },
        );
        Ok(())
    }

    async fn add_user_to_group(&self, group: &str, user: &str) -> Result<(), ApiError> {
        let mut state = self.state();
        if state.invisible_users > 0 {
            state.invisible_users -= 1;
            return Err(ApiError::NotFound);
        }
        if !state.users.contains_key(user) {
            return Err(ApiError::NotFound);
        }
        let members = state.groups.get_mut(group).ok_or(ApiError::NotFound)?;
        members.insert(user.into());
        Ok(())
    }

    async fn remove_user_from_group(&self, group: &str, user: &str) -> Result<(), ApiError> {
        let mut state = self.state();
        state.removal_attempts += 1;
        let members = state.groups.get_mut(group).ok_or(ApiError::NotFound)?;
        if members.remove(user) {
            Ok(())
        } else {
            Err(ApiError::NotFound)
        }
    }

    async fn group_users(&self, group: &str) -> Result<Vec<User>, ApiError> {
        let state = self.state();
        let members = state.groups.get(group).ok_or(ApiError::NotFound)?;
        Ok(members
            .iter()
            .map(|name| User {
                name: name.clone(),
                path: state.users[name].path.clone(),
                created: state.users[name].created,
            })
            .collect())
    }

    async fn user_tags(&self, user: &str) -> Result<Vec<(String, String)>, ApiError> {
        let state = self.state();
        Ok(state
            .users
            .get(user)
            .ok_or(ApiError::NotFound)?
            .tags
            .clone())
    }

    async fn create_access_key(&self, user: &str) -> Result<(String, Secret), ApiError> {
        let mut state = self.state();
        if state.key_creation_fails {
            return Err(ApiError::Failed {
                status: 409,
                code: "LimitExceeded".into(),
            });
        }
        state.keys_issued += 1;
        let id = format!("AKIA{:016}", state.keys_issued);
        let user = state.users.get_mut(user).ok_or(ApiError::NotFound)?;
        user.keys.push(id.clone());
        Ok((id, Secret::new("s".repeat(40))))
    }

    async fn access_keys(&self, user: &str) -> Result<Vec<String>, ApiError> {
        let mut state = self.state();
        if let Some(answer) = state.key_reads.pop_front() {
            return answer;
        }
        Ok(state
            .users
            .get(user)
            .ok_or(ApiError::NotFound)?
            .keys
            .clone())
    }

    async fn delete_access_key(&self, user: &str, key_id: &str) -> Result<(), ApiError> {
        let mut state = self.state();
        state.removal_attempts += 1;
        let user = state.users.get_mut(user).ok_or(ApiError::NotFound)?;
        let before = user.keys.len();
        user.keys.retain(|key| key != key_id);
        if user.keys.len() == before {
            return Err(ApiError::NotFound);
        }
        state.deleted_keys.push(key_id.into());
        Ok(())
    }

    async fn delete_user(&self, user: &str) -> Result<(), ApiError> {
        let mut state = self.state();
        state.removal_attempts += 1;
        let in_group = state.groups.values().any(|members| members.contains(user));
        let found = state.users.get(user).ok_or(ApiError::NotFound)?;
        if !found.keys.is_empty() || in_group {
            return Err(ApiError::Conflict);
        }
        state.users.remove(user);
        Ok(())
    }
}
