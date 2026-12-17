use std::time::Duration;

use ulid::Ulid;

use super::fake::{ADMIN, BUCKET, FakeGoogle, PROJECT};
use super::*;

fn provisioner(google: FakeGoogle) -> GoogleProvisioner<FakeGoogle> {
    let retry = Retry {
        attempts: 4,
        first_delay: Duration::ZERO,
    };
    GoogleProvisioner::new(google, PROJECT.into(), BUCKET.into(), retry)
}

fn member(name: &str) -> Author {
    Author {
        id: MemberId(Ulid::new()),
        name: name.into(),
    }
}

fn key_email(credential: &Credential) -> String {
    let Credential::GcsServiceAccountKey(key) = credential else {
        panic!("not a Google key");
    };
    let key: serde_json::Value = serde_json::from_str(key.expose()).unwrap();
    key["client_email"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn new_member_gets_the_member_role_on_the_bucket_and_is_listed() {
    let provisioner = provisioner(FakeGoogle::default());
    let alex = member(&"ü".repeat(60));

    let credential = provisioner.add_member(&alex).await.unwrap();

    let email = key_email(&credential);
    assert_eq!(
        email,
        format!(
            "m-{}@{PROJECT}.iam.gserviceaccount.com",
            alex.id.0.to_string().to_ascii_lowercase()
        )
    );
    let principal = format!("serviceAccount:{email}");
    assert_eq!(
        provisioner
            .api
            .members_of(&format!("projects/{PROJECT}/roles/registerMemberFiles")),
        [principal]
    );
    assert_eq!(
        provisioner.members().await.unwrap(),
        [MemberAccess {
            member: alex.id,
            name: "ü".repeat(50),
        }]
    );
}

#[tokio::test]
async fn policy_writes_wait_for_a_new_account_and_for_concurrent_changes() {
    let google = FakeGoogle::default();
    {
        let mut state = google.state();
        state.invisible_writes = 2;
        state.conflicting_writes = 1;
    }
    let provisioner = provisioner(google);

    provisioner.add_member(&member("Alex")).await.unwrap();

    assert_eq!(
        provisioner.api.members_of(&provisioner.member_role()).len(),
        1
    );
}

#[tokio::test]
async fn failed_invite_leaves_no_account_or_grant_behind() {
    let google = FakeGoogle::default();
    google.state().key_creation_fails = true;
    let before = google.state().policy.clone();
    let provisioner = provisioner(google);

    let error = provisioner.add_member(&member("Alex")).await.unwrap_err();

    assert!(matches!(error, ProvisionError::Provider(_)), "{error:?}");
    let state = provisioner.api.state();
    assert_eq!(state.policy, before);
    assert_eq!(state.accounts.keys().collect::<Vec<_>>(), [ADMIN]);
}

#[tokio::test]
async fn revoke_removes_only_that_member_and_can_be_repeated() {
    let provisioner = provisioner(FakeGoogle::default());
    let (alex, sam) = (member("Alex"), member("Sam"));
    provisioner.add_member(&alex).await.unwrap();
    let kept = provisioner.add_member(&sam).await.unwrap();

    provisioner.revoke(alex.id).await.unwrap();
    provisioner.revoke(alex.id).await.unwrap();

    let principal = format!("serviceAccount:{}", key_email(&kept));
    assert_eq!(
        provisioner.api.members_of(&provisioner.member_role()),
        [principal]
    );
    assert_eq!(
        provisioner
            .api
            .members_of(&format!("projects/{PROJECT}/roles/registerBucket")),
        [format!("serviceAccount:{ADMIN}")]
    );
    let members: Vec<_> = provisioner
        .members()
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.member)
        .collect();
    assert_eq!(members, [sam.id]);
}

#[tokio::test]
async fn revoke_leaves_a_member_s_other_roles_and_the_owner_s_own_alone() {
    let provisioner = provisioner(FakeGoogle::default());
    let alex = member("Alex");
    let email = key_email(&provisioner.add_member(&alex).await.unwrap());
    let principal = format!("serviceAccount:{email}");
    provisioner.api.state().policy.bindings.push(Binding {
        role: "roles/storage.objectViewer".into(),
        members: vec![principal.clone()],
        condition: None,
    });
    let owner_bindings: Vec<Binding> = (provisioner.api.state().policy.bindings.iter())
        .filter(|b| b.members.contains(&format!("serviceAccount:{ADMIN}")))
        .cloned()
        .collect();

    provisioner.revoke(alex.id).await.unwrap();

    let state = provisioner.api.state();
    assert!(!state.accounts.contains_key(&email));
    for binding in owner_bindings {
        assert!(state.policy.bindings.contains(&binding), "{binding:?}");
    }
    drop(state);
    assert_eq!(
        provisioner.api.members_of("roles/storage.objectViewer"),
        [principal]
    );
    assert!(
        provisioner
            .api
            .members_of(&provisioner.member_role())
            .is_empty()
    );
}

#[tokio::test]
async fn missing_bucket_settings_are_reported() {
    let google = FakeGoogle::default();
    {
        let mut state = google.state();
        state.settings.public_access_prevented = false;
        state.settings.aborts_incomplete_uploads = false;
    }

    let problems = provisioner(google).bucket_problems().await.unwrap();

    assert_eq!(
        problems,
        [
            BucketProblem::PublicAccessPossible,
            BucketProblem::NoCleanupOfInterruptedUploads
        ]
    );
}

#[tokio::test]
async fn member_management_is_confirmed_on_a_member_account_since_the_owner_account_is_left_out() {
    let google = FakeGoogle::default();
    google.state().project_omits_account_rights = true;
    let provisioner = provisioner(google);
    provisioner.add_member(&member("Alex")).await.unwrap();

    let rights = provisioner.check_member_management().await.unwrap();

    assert_eq!(rights, MemberRights::Confirmed);
}

#[tokio::test]
async fn member_management_is_unconfirmed_when_the_accounts_cannot_be_listed() {
    let provisioner = provisioner(FakeGoogle::default());
    provisioner.add_member(&member("Alex")).await.unwrap();
    provisioner.api.state().list_fails = true;

    let rights = provisioner.check_member_management().await.unwrap();

    assert_eq!(rights, MemberRights::Unconfirmed);
}

#[tokio::test]
async fn only_a_missing_right_granted_without_condition_refuses_the_key() {
    let conditional = FakeGoogle::default();
    conditional.state().withheld = vec!["storage.buckets.setIamPolicy"];
    let unconditional = FakeGoogle::default();
    unconditional.state().withheld = vec!["storage.buckets.getIamPolicy"];

    let conditional = provisioner(conditional).check_member_management().await;
    let unconditional = provisioner(unconditional).check_member_management().await;

    assert_eq!(conditional.unwrap(), MemberRights::Unconfirmed);
    assert!(matches!(
        unconditional,
        Err(ProvisionError::PermissionDenied)
    ));
}

#[test]
fn setup_command_carries_the_script_unchanged() {
    let command = setup_command();
    let encoded = command
        .strip_prefix("bash -c \"$(echo ")
        .and_then(|rest| rest.strip_suffix(" | base64 -d)\" register-setup"))
        .unwrap();

    let script = data_encoding::BASE64.decode(encoded.as_bytes()).unwrap();

    assert_eq!(script, SETUP_SCRIPT.as_bytes());
    assert!(
        !SETUP_SCRIPT.contains('\r'),
        "the script needs LF line endings"
    );
}

#[test]
fn owner_key_command_names_the_bucket_and_refuses_what_a_shell_would_run() {
    assert_eq!(
        replace_owner_key_command(Some(BUCKET)),
        Some(format!("{} --replace-owner-key {BUCKET}", setup_command()))
    );
    assert_eq!(
        replace_owner_key_command(None),
        Some(format!("{} --replace-owner-key", setup_command()))
    );
    assert_eq!(
        replace_owner_key_command(Some("register-x; rm -rf ~")),
        None
    );
}

#[tokio::test]
async fn owner_computers_cannot_be_shown_or_ended_yet() {
    let provisioner = provisioner(FakeGoogle::default());

    let listed = provisioner.owner_devices().await;
    let ended = provisioner.end_owner_device("any").await;

    assert!(matches!(
        listed,
        Err(ProvisionError::OwnerDevicesUnsupported)
    ));
    assert!(matches!(
        ended,
        Err(ProvisionError::OwnerDevicesUnsupported)
    ));
}
