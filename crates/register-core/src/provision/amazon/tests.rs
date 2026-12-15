use std::time::Duration;

use ulid::Ulid;

use super::fake::{ACCOUNT, BUCKET, FakeAmazon, FakeUser};
use super::*;

const MEMBERS: &str = "register-k3x9q2mzab-members";
const OWNERS: &str = "register-k3x9q2mzab-owners";

fn provisioner(amazon: FakeAmazon) -> AmazonProvisioner<FakeAmazon> {
    let retry = Retry {
        attempts: 4,
        first_delay: Duration::ZERO,
    };
    AmazonProvisioner::new(amazon, BUCKET.into(), retry)
}

fn member(name: &str) -> Author {
    Author {
        id: MemberId(Ulid::new()),
        name: name.into(),
    }
}

fn user_of(member: &Author) -> String {
    format!("m-{}", member.id.0.to_string().to_ascii_lowercase())
}

#[tokio::test]
async fn new_member_gets_a_user_in_the_members_group_with_the_member_boundary_and_is_listed() {
    let provisioner = provisioner(FakeAmazon::default());
    let alex = member(&"ü".repeat(60));

    let credential = provisioner.add_member(&alex).await.unwrap();

    let Credential::S3AccessKey { access_key_id, .. } = credential else {
        panic!("not an S3 key");
    };
    {
        let state = provisioner.api.state();
        let user = &state.users[&user_of(&alex)];
        assert_eq!(user.path, format!("/{BUCKET}/members/"));
        assert_eq!(
            user.boundary,
            format!("arn:aws:iam::{ACCOUNT}:policy/{BUCKET}/{BUCKET}-member-files")
        );
        assert_eq!(user.keys, [access_key_id]);
        assert!(state.groups[MEMBERS].contains(&user_of(&alex)));
    }
    assert_eq!(
        provisioner.members().await.unwrap(),
        [MemberAccess {
            member: alex.id,
            name: "ü".repeat(50),
        }]
    );
}

#[tokio::test]
async fn joining_the_group_waits_for_a_user_created_moments_ago() {
    let amazon = FakeAmazon::default();
    amazon.state().invisible_users = 2;
    let provisioner = provisioner(amazon);

    provisioner.add_member(&member("Alex")).await.unwrap();

    assert_eq!(provisioner.api.state().groups[MEMBERS].len(), 1);
}

#[tokio::test]
async fn a_member_whose_key_cannot_be_issued_is_removed_again() {
    let amazon = FakeAmazon::default();
    amazon.state().key_creation_fails = true;
    let provisioner = provisioner(amazon);

    provisioner.add_member(&member("Alex")).await.unwrap_err();

    let state = provisioner.api.state();
    assert!(state.users.is_empty());
    assert!(state.groups[MEMBERS].is_empty());
}

#[tokio::test]
async fn revoking_removes_the_members_keys_group_and_user_and_succeeds_again() {
    let provisioner = provisioner(FakeAmazon::default());
    let alex = member("Alex");
    provisioner.add_member(&alex).await.unwrap();

    provisioner.revoke(alex.id).await.unwrap();
    provisioner.revoke(alex.id).await.unwrap();

    let state = provisioner.api.state();
    assert!(state.users.is_empty());
    assert!(state.groups[MEMBERS].is_empty());
}

#[tokio::test]
async fn revoking_finishes_a_removal_that_stopped_after_the_keys() {
    let provisioner = provisioner(FakeAmazon::default());
    let alex = member("Alex");
    provisioner.add_member(&alex).await.unwrap();
    provisioner
        .api
        .state()
        .users
        .get_mut(&user_of(&alex))
        .unwrap()
        .keys
        .clear();

    provisioner.revoke(alex.id).await.unwrap();

    assert!(provisioner.api.state().users.is_empty());
}

#[tokio::test]
async fn only_the_registers_member_users_are_listed() {
    let provisioner = provisioner(FakeAmazon::default());
    let alex = member("Alex");
    provisioner.add_member(&alex).await.unwrap();
    {
        let mut state = provisioner.api.state();
        for (name, path) in [
            ("someone", format!("/{BUCKET}/members/")),
            ("m-01jf0000000000000000000001", "/elsewhere/".into()),
        ] {
            state.users.insert(
                name.into(),
                FakeUser {
                    path,
                    ..FakeUser::default()
                },
            );
            state.groups.get_mut(MEMBERS).unwrap().insert(name.into());
        }
        let device = "o-01jf0000000000000000000002";
        state.users.insert(
            device.into(),
            FakeUser {
                path: format!("/{BUCKET}/owners/"),
                ..FakeUser::default()
            },
        );
        state.groups.get_mut(OWNERS).unwrap().insert(device.into());
    }

    let members = provisioner.members().await.unwrap();

    assert_eq!(
        members,
        [MemberAccess {
            member: alex.id,
            name: "Alex".into(),
        }]
    );
}

#[tokio::test]
async fn bucket_problems_name_exactly_the_settings_the_bucket_lacks() {
    let provisioner = provisioner(FakeAmazon::default());
    assert_eq!(provisioner.bucket_problems().await.unwrap(), []);

    provisioner.api.state().settings = BucketSettings::default();

    assert_eq!(
        provisioner.bucket_problems().await.unwrap(),
        [
            BucketProblem::PerFileAccessRules,
            BucketProblem::PublicAccessPossible,
            BucketProblem::NoDeletedFileRetention,
            BucketProblem::NoCleanupOfInterruptedUploads,
        ]
    );
}

#[tokio::test]
async fn member_management_is_confirmed_by_the_simulator_with_the_member_boundary() {
    let provisioner = provisioner(FakeAmazon::default());

    let rights = provisioner.check_member_management().await.unwrap();

    assert_eq!(rights, MemberRights::Confirmed);
    let asked = provisioner.api.state().asked.clone();
    let boundary = format!("arn:aws:iam::{ACCOUNT}:policy/{BUCKET}/{BUCKET}-member-files");
    assert!(asked.contains(&(
        "iam:CreateUser".into(),
        format!("arn:aws:iam::{ACCOUNT}:user/{BUCKET}/members/m-check"),
        Some(boundary),
    )));
    assert!(asked.contains(&(
        "iam:AddUserToGroup".into(),
        format!("arn:aws:iam::{ACCOUNT}:group/{BUCKET}/{MEMBERS}"),
        None,
    )));
}

#[tokio::test]
async fn a_right_the_simulator_denies_refuses_member_management() {
    let amazon = FakeAmazon::default();
    amazon.state().withheld = vec!["iam:CreateAccessKey"];

    let refused = provisioner(amazon).check_member_management().await;

    assert!(matches!(refused, Err(ProvisionError::PermissionDenied)));
}

#[tokio::test]
async fn a_key_that_may_not_ask_the_simulator_leaves_member_management_unconfirmed() {
    let amazon = FakeAmazon::default();
    amazon.state().simulator_denied = true;

    let rights = provisioner(amazon).check_member_management().await.unwrap();

    assert_eq!(rights, MemberRights::Unconfirmed);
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
fn owner_access_commands_name_the_bucket_and_refuse_what_a_shell_would_run() {
    assert_eq!(
        owner_access_command(OwnerAccessMode::ReplaceAll, Some(BUCKET)),
        Some(format!(
            "{} --replace-owner-access {BUCKET}",
            setup_command()
        ))
    );
    assert_eq!(
        owner_access_command(OwnerAccessMode::AddOne, None),
        Some(format!("{} --add-device", setup_command()))
    );
    assert_eq!(
        owner_access_command(OwnerAccessMode::AddOne, Some("register-x; rm -rf ~")),
        None
    );
}
