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
    assert_eq!(provisioner.api.state().simulation_calls, 3);
    let asked = provisioner.api.state().asked.clone();
    let boundary = format!("arn:aws:iam::{ACCOUNT}:policy/{BUCKET}/{BUCKET}-member-files");
    let member = format!("arn:aws:iam::{ACCOUNT}:user/{BUCKET}/members/m-check");
    let group = format!("arn:aws:iam::{ACCOUNT}:group/{BUCKET}/{MEMBERS}");
    assert!(asked.contains(&("iam:CreateUser".into(), member.clone(), Some(boundary))));
    for action in [
        "iam:TagUser",
        "iam:ListUserTags",
        "iam:CreateAccessKey",
        "iam:ListAccessKeys",
        "iam:DeleteAccessKey",
        "iam:DeleteUser",
    ] {
        assert!(
            asked.contains(&(action.into(), member.clone(), None)),
            "{action}"
        );
    }
    for action in [
        "iam:AddUserToGroup",
        "iam:RemoveUserFromGroup",
        "iam:GetGroup",
    ] {
        assert!(
            asked.contains(&(action.into(), group.clone(), None)),
            "{action}"
        );
    }
}

fn failed(code: &str) -> Result<(), ApiError> {
    Err(ApiError::Failed {
        status: 400,
        code: code.into(),
    })
}

#[tokio::test]
async fn only_the_throttled_simulation_is_retried() {
    let owner = provisioner(FakeAmazon::default());
    owner.api.state().simulations =
        [Ok(()), failed("Throttling"), failed("ThrottlingException")].into();

    assert_eq!(
        owner.check_member_management().await.unwrap(),
        MemberRights::Confirmed
    );
    let state = owner.api.state();
    assert_eq!(state.simulation_calls, 5);
    assert_eq!(state.asked.len(), 10);
}

#[tokio::test]
async fn persistent_throttling_stops_at_the_attempt_limit() {
    let owner = provisioner(FakeAmazon::default());
    owner.api.state().simulations = (0..owner.retry.attempts)
        .map(|_| failed("Throttling"))
        .collect();

    assert!(matches!(
        owner.check_member_management().await,
        Err(ProvisionError::Provider(_))
    ));
    assert_eq!(
        owner.api.state().simulation_calls,
        owner.retry.attempts as usize
    );
}

#[tokio::test]
async fn a_simulation_error_other_than_throttling_is_final() {
    let owner = provisioner(FakeAmazon::default());
    owner
        .api
        .state()
        .simulations
        .push_back(failed("ValidationError"));

    assert!(matches!(
        owner.check_member_management().await,
        Err(ProvisionError::Provider(_))
    ));
    assert_eq!(owner.api.state().simulation_calls, 1);
}

#[tokio::test]
async fn a_right_the_simulator_denies_refuses_member_management() {
    for action in ["iam:CreateUser", "iam:ListAccessKeys", "iam:GetGroup"] {
        let amazon = FakeAmazon::default();
        amazon.state().withheld = vec![action];

        let refused = provisioner(amazon).check_member_management().await;

        assert!(
            matches!(refused, Err(ProvisionError::PermissionDenied)),
            "{action}"
        );
    }
}

#[tokio::test]
async fn a_key_that_may_not_ask_the_simulator_leaves_member_management_unconfirmed() {
    let amazon = FakeAmazon::default();
    amazon.state().simulations.push_back(Err(ApiError::Denied));

    let rights = provisioner(amazon).check_member_management().await.unwrap();

    assert_eq!(rights, MemberRights::Unconfirmed);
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

const THIS_COMPUTER: &str = "o-01jf0000000000000000000000";

/// An identity in the owners path: in the owners group unless `grouped` is false, with keys
/// `keys`, named `name`, made `minutes_ago`.
fn owner_identity(
    provisioner: &AmazonProvisioner<FakeAmazon>,
    user: &str,
    name: Option<&str>,
    keys: &[&str],
    minutes_ago: u64,
) {
    let mut state = provisioner.api.state();
    let created = Timestamp::now().saturating_sub(Duration::from_secs(minutes_ago * 60));
    state.users.insert(
        user.into(),
        FakeUser {
            path: format!("/{BUCKET}/owners/"),
            tags: name
                .map(|name| vec![(NAME_TAG.to_owned(), name_tag(name))])
                .unwrap_or_default(),
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            created: Some(created),
            ..FakeUser::default()
        },
    );
    state.groups.get_mut(OWNERS).unwrap().insert(user.into());
}

#[tokio::test]
async fn owner_computers_come_from_the_owners_group_with_their_names_and_this_one_marked() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(
        &provisioner,
        THIS_COMPUTER,
        Some("Studio Mac"),
        &["AKIATHIS"],
        90,
    );
    owner_identity(&provisioner, "o-laptop", None, &["AKIALAPTOP"], 30);
    {
        let mut state = provisioner.api.state();
        state.users.insert(
            "o-elsewhere".into(),
            FakeUser {
                path: "/elsewhere/".into(),
                keys: vec!["AKIAELSEWHERE".into()],
                ..FakeUser::default()
            },
        );
        state
            .groups
            .get_mut(OWNERS)
            .unwrap()
            .insert("o-elsewhere".into());
    }
    let alex = member("Alex");
    provisioner.add_member(&alex).await.unwrap();
    let issued = provisioner.api.state().keys_issued;

    let listed = provisioner.owner_devices().await.unwrap();

    let summary: Vec<_> = (listed.devices.iter())
        .map(|device| {
            (
                device.id.as_str(),
                device.name.as_deref(),
                device.this_computer,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("o-01jf0000000000000000000000", Some("Studio Mac"), true),
            ("o-laptop", None, false),
        ]
    );
    assert!(listed.devices.iter().all(|device| device.added.is_some()));
    assert_eq!(listed.ending_takes_effect, EndingTakesEffect::WithinAMinute);
    assert_eq!(provisioner.api.state().keys_issued, issued);
}

#[tokio::test]
async fn ending_another_computer_takes_its_keys_its_place_and_its_identity_and_makes_nothing() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(&provisioner, THIS_COMPUTER, None, &["AKIATHIS"], 90);
    owner_identity(&provisioner, "o-laptop", None, &["AKIALAPTOP"], 30);

    let ended = provisioner.end_owner_device("o-laptop").await.unwrap();

    assert_eq!(ended, Ended::AnotherComputer);
    let state = provisioner.api.state();
    assert_eq!(state.users.keys().collect::<Vec<_>>(), [THIS_COMPUTER]);
    assert_eq!(
        state.groups[OWNERS].iter().collect::<Vec<_>>(),
        [THIS_COMPUTER]
    );
    assert_eq!(state.users[THIS_COMPUTER].keys, ["AKIATHIS"]);
    assert_eq!(state.keys_issued, 0);
}

#[tokio::test]
async fn a_computer_ending_itself_deletes_its_keys_the_one_in_use_last_and_nothing_more() {
    let mut provisioner = provisioner(FakeAmazon::default());
    provisioner.own_key = Some("AKIAINUSE".into());
    owner_identity(
        &provisioner,
        THIS_COMPUTER,
        None,
        &["AKIAINUSE", "AKIASPARE"],
        90,
    );

    let ended = provisioner.end_owner_device(THIS_COMPUTER).await.unwrap();

    assert_eq!(ended, Ended::ThisComputer);
    let state = provisioner.api.state();
    assert_eq!(state.deleted_keys, ["AKIASPARE", "AKIAINUSE"]);
    assert!(state.groups[OWNERS].contains(THIS_COMPUTER));
}

#[tokio::test]
async fn listing_keeps_a_computer_whose_key_appears_on_the_second_read() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(&provisioner, "o-laptop", None, &["laptop"], 30);
    provisioner.api.state().key_reads.push_back(Ok(vec![]));

    let listed = provisioner.owner_devices().await.unwrap();

    let state = provisioner.api.state();
    assert_eq!(state.removal_attempts, 0);
    assert!(state.groups[OWNERS].contains("o-laptop"));
    assert_eq!(listed.devices[0].id, "o-laptop");
}

#[tokio::test]
async fn listing_requires_two_successful_empty_key_reads_before_removing_a_computer() {
    for answers in [
        vec![Err(ApiError::NotFound)],
        vec![Ok(vec![]), Err(ApiError::NotFound)],
        vec![Ok(vec![]), Err(ApiError::Denied)],
    ] {
        let provisioner = provisioner(FakeAmazon::default());
        owner_identity(&provisioner, "o-laptop", None, &[], 30);
        provisioner.api.state().key_reads = answers.into();

        provisioner.owner_devices().await.unwrap();

        assert_eq!(provisioner.api.state().removal_attempts, 0);
    }
}

#[tokio::test]
async fn listing_never_cleans_up_the_computer_making_the_request() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(&provisioner, THIS_COMPUTER, None, &[], 30);

    let listed = provisioner.owner_devices().await.unwrap();

    assert_eq!(provisioner.api.state().removal_attempts, 0);
    assert!(listed.devices.is_empty());
}

#[tokio::test]
async fn identities_without_a_key_are_never_listed_and_are_removed_once_old_enough() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(&provisioner, THIS_COMPUTER, None, &["AKIATHIS"], 90);
    owner_identity(&provisioner, "o-ended", None, &[], 11);
    owner_identity(&provisioner, "o-being-added", None, &[], 9);

    let listed = provisioner.owner_devices().await.unwrap();

    assert_eq!(listed.devices.len(), 1);
    let state = provisioner.api.state();
    assert_eq!(state.removal_attempts, 2);
    assert!(!state.users.contains_key("o-ended"));
    assert!(state.groups[OWNERS].contains("o-being-added"));
}

#[tokio::test]
async fn only_an_owner_computer_can_be_ended() {
    let provisioner = provisioner(FakeAmazon::default());
    owner_identity(&provisioner, THIS_COMPUTER, None, &["AKIATHIS"], 90);
    let alex = member("Alex");
    provisioner.add_member(&alex).await.unwrap();

    let refused = provisioner.end_owner_device(&user_of(&alex)).await;

    assert!(matches!(refused, Err(ProvisionError::UnknownDevice)));
    assert_eq!(provisioner.api.state().users[&user_of(&alex)].keys.len(), 1);
}

#[test]
fn a_computer_name_reaches_the_setup_command_only_encoded() {
    let hostile = "Mia's Mac\"; rm -rf ~ $(reboot) `id`";

    let option = name_option(hostile).unwrap();

    let encoded = option.strip_prefix("--name ").unwrap();
    assert!(
        (encoded.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "{encoded}"
    );
    assert_eq!(
        BASE64URL_NOPAD.decode(encoded.as_bytes()).unwrap(),
        hostile.as_bytes()
    );
    assert_eq!(name_option("line\nbreak"), None);

    let limit = "é".repeat(50);
    let option = name_option(&limit).unwrap();
    let encoded = option.strip_prefix("--name ").unwrap();
    assert_eq!(
        BASE64URL_NOPAD.decode(encoded.as_bytes()).unwrap(),
        limit.as_bytes()
    );
    assert!(name_option(&"é".repeat(51)).is_none());
}
