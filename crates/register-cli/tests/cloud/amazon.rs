use register_core::engine::{Credential, MemberId, MemberRights, OwnerSetup, Provisioner};
use register_core::provision::ProvisionError;
use register_core::provision::amazon::{AmazonApi, ApiError, HttpAmazonApi};
use register_core::store::Bucket;

#[path = "../../../register-core/src/provision/amazon/member_user.rs"]
mod member_user;

pub(super) async fn check_owner(owner: &dyn Provisioner) {
    let reason = match owner.check_member_management().await {
        Ok(MemberRights::Confirmed) => return,
        Ok(MemberRights::Unconfirmed) => "simulator unavailable",
        Err(ProvisionError::PermissionDenied) => "permission denied",
        Err(ProvisionError::Provider(source))
            if source
                .downcast_ref::<ApiError>()
                .is_some_and(ApiError::throttled) =>
        {
            "still throttled after retries"
        }
        Err(_) => "unexpected failure",
    };
    eprintln!("Amazon owner permission check failed: {reason}");
    panic!()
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
        && owner.check_member_management().await? == MemberRights::Confirmed
        && owner.members().await?.iter().all(|m| m.member != id)
    {
        Ok(())
    } else {
        Err(ProvisionError::PermissionDenied)
    }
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
