use std::time::Duration;

use register_core::engine::{Credential, MemberId, MemberRights, OwnerSetup, Provisioner};
use register_core::provision::ProvisionError;
use register_core::provision::amazon::{AmazonApi, ApiError, HttpAmazonApi};
use register_core::store::Bucket;

#[path = "../../../register-core/src/provision/amazon/member_user.rs"]
mod member_user;

fn throttled(error: &ProvisionError) -> bool {
    let ProvisionError::Provider(source) = error else {
        return false;
    };
    matches!(source.downcast_ref::<ApiError>(), Some(ApiError::Failed { code, .. })
        if matches!(code.as_str(), "Throttling" | "ThrottlingException"))
}

pub(super) async fn member_rights(owner: &dyn Provisioner) -> Result<MemberRights, ProvisionError> {
    for delay in [5, 10, 20] {
        let result = owner.check_member_management().await;
        if !result.as_ref().is_err_and(throttled) {
            return result;
        }
        eprintln!("Amazon throttled the permission check, retrying in {delay}s");
        tokio::time::sleep(Duration::from_secs(delay)).await;
    }
    owner.check_member_management().await
}

pub(super) async fn check_owner(owner: &dyn Provisioner) {
    assert!(matches!(
        member_rights(owner).await,
        Ok(MemberRights::Confirmed)
    ));
}

pub(super) struct Recovery {
    api: HttpAmazonApi,
}

impl Recovery {
    pub(super) fn new(setup: &OwnerSetup) -> Option<Self> {
        let (
            Bucket::S3 {
                region: Some(region),
                ..
            },
            Credential::S3AccessKey {
                access_key_id,
                secret_access_key,
            },
        ) = (&setup.location.bucket, &setup.credential)
        else {
            return None;
        };
        Some(Self {
            api: HttpAmazonApi::new(region, access_key_id, secret_access_key).unwrap(),
        })
    }

    pub(super) async fn revoke(
        &self,
        owner: &dyn Provisioner,
        id: MemberId,
    ) -> Result<(), ProvisionError> {
        match owner.revoke(id).await {
            Err(ProvisionError::PermissionDenied) => {
                let keys = self.api.access_keys(&member_user::user_name(id)).await;
                confirm_absence(owner, id, keys).await
            }
            result => result,
        }
    }
}

async fn confirm_absence(
    owner: &dyn Provisioner,
    id: MemberId,
    keys: Result<Vec<String>, ApiError>,
) -> Result<(), ProvisionError> {
    // A missing user no longer has the allowed IAM path. Even an empty key list
    // means the user still exists, possibly outside the group.
    if matches!(keys, Err(ApiError::Denied | ApiError::NotFound))
        && member_rights(owner).await? == MemberRights::Confirmed
        && owner.members().await?.iter().all(|m| m.member != id)
    {
        Ok(())
    } else {
        Err(ProvisionError::PermissionDenied)
    }
}

#[test]
fn only_amazon_throttling_retries_the_permission_check() {
    let failed = |code: &str| {
        ProvisionError::from(ApiError::Failed {
            status: 400,
            code: code.into(),
        })
    };
    assert!(throttled(&failed("Throttling")));
    assert!(throttled(&failed("ThrottlingException")));
    assert!(!throttled(&failed("ValidationError")));
    assert!(!throttled(&ProvisionError::PermissionDenied));
}

fn local_owner() -> (tempfile::TempDir, Box<dyn Provisioner>) {
    use register_core::engine::{Provider, local};

    let home = tempfile::tempdir().unwrap();
    let setup = local::setup();
    let owner = local::Folder(home.path().to_owned())
        .provisioner(&setup.location, &setup.credential)
        .unwrap();
    (home, owner)
}

#[tokio::test]
async fn an_empty_key_list_still_identifies_an_existing_user_outside_the_group() {
    use ulid::Ulid;

    let (_home, owner) = local_owner();
    let id = MemberId(Ulid::new());

    assert!(confirm_absence(&*owner, id, Ok(vec![])).await.is_err());
    for error in [ApiError::Denied, ApiError::NotFound] {
        confirm_absence(&*owner, id, Err(error)).await.unwrap();
    }
}

#[tokio::test]
async fn denied_key_lookup_cannot_confirm_removal_of_a_listed_member() {
    use register_core::engine::Author;
    use ulid::Ulid;

    let (_home, owner) = local_owner();
    let id = MemberId(Ulid::new());
    owner
        .add_member(&Author {
            id,
            name: "Alex".into(),
        })
        .await
        .unwrap();

    assert!(
        confirm_absence(&*owner, id, Err(ApiError::Denied))
            .await
            .is_err()
    );
}
