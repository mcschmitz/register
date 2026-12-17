//! `setup/amazon/setup.sh` against a stand-in for `aws` that keeps buckets, groups, policies,
//! users and keys as files.

use std::fs;
use std::path::Path;
use std::process::Output;

use data_encoding::BASE64URL_NOPAD;
use register_core::engine::{Credential, RemoteLocation};

use crate::stand_in;

const BUCKET: &str = "register-band4k3x9q2m";

/// Logs each call, with the content of any file it passes, and its end with its exit status to
/// `calls`. Fails the operation named in `fail`, waits at the one named in `hang` until `go`
/// exists, and answers the plan question from `plan` (no file: no plan record).
const FAKE_AWS: &str = r#"#!/usr/bin/env bash
set -uo pipefail
state="$FAKE_STATE"
echo "$*" >>"$state/calls"
for a in "$@"; do
  [[ "$a" == file://* ]] && cat "${a#file://}" >>"$state/calls" && echo >>"$state/calls"
done
arg() { local want=$1; shift; while [[ $# -gt 0 ]]; do [[ "$1" == "$want" ]] && { echo "$2"; return; }; shift; done; }
op="$1 $2"
trap 'echo "end $op: $?" >>"$state/calls"' EXIT
if [[ -e "$state/hang" && "$(cat "$state/hang")" == "$2" ]]; then
  rm "$state/hang"; touch "$state/reached"
  until [[ -e "$state/go" ]]; do sleep 0.05; done
fi
if [[ -e "$state/fail" && "$(cat "$state/fail")" == "$2" ]]; then
  echo "An error occurred (InternalError) when calling it" >&2; exit 254
fi
user=$(arg --user-name "$@"); group=$(arg --group-name "$@"); bucket=$(arg --bucket "$@")
mkdir -p "$state/users" "$state/groups" "$state/policies"
touch "$state/buckets"
case "$op" in
  "sts get-caller-identity") echo 111122223333 ;;
  "freetier get-account-plan-state")
    if [[ -e "$state/plan" ]]; then cat "$state/plan"; else
      echo "An error occurred (ResourceNotFoundException): Missing data for account" >&2; exit 254; fi ;;
  "s3api list-buckets")
    if [[ -e "$state/owned" ]]; then
      query=$(arg --query "$@")
      [[ "$query" == *"Name=="* ]] || exit 2
      echo "already owned"
    else
      tr '\n' ' ' <"$state/buckets"; echo
    fi ;;
  "s3api create-bucket") echo "$bucket" >>"$state/buckets" ;;
  "s3api delete-bucket") grep -vx "$bucket" "$state/buckets" >"$state/b" || true; mv "$state/b" "$state/buckets" ;;
  "s3api get-bucket-location") echo eu-central-1 ;;
  "s3api list-objects-v2") [[ "$bucket" == register-new4c3d4e5 ]] && echo None || echo register.json ;;
  "s3 cp")
    case "$3" in
      "s3://$BUCKET/register.json") echo '{"format":1,"id":"x","name":"Band"}' ;;
      "s3://register-new4c3d4e5/register.json") echo "fatal error: Key \"register.json\" does not exist" >&2; exit 1 ;;
      *) printf '{"format":1,"id":"y","name":"Duo\\u001b[2J"}' ;;
    esac ;;
  "s3api "*) ;;
  "iam get-group") [[ -e "$state/groups/$group" ]] ;;
  "iam create-group")
    touch "$state/groups/$group"
    if [[ -e "$state/group-collision" ]]; then exit 254; fi ;;
  "iam delete-group") rm "$state/groups/$group" ;;
  "iam create-policy")
    name=$(arg --policy-name "$@"); path=$(arg --path "$@")
    echo "arn:aws:iam::111122223333:policy$path$name" | tee "$state/policies/$name" ;;
  "iam list-policies") cat "$state/policies/"* 2>/dev/null | grep "policy$(arg --path-prefix "$@")" | tr '\n' ' '; echo ;;
  "iam delete-policy") rm "$state/policies/${3##*/}" 2>/dev/null || rm "$state/policies/$(basename "$(arg --policy-arn "$@")")" ;;
  "iam attach-group-policy"|"iam detach-group-policy") ;;
  "iam list-attached-group-policies") ;;
  "iam create-user")
    mkdir -p "$state/users/$user/keys"; arg --path "$@" >"$state/users/$user/path"
    if [[ -e "$state/user-collision" ]]; then
      echo "existing" >"$state/users/$user/group"
      touch "$state/users/$user/keys/existing"
      exit 254
    fi
    tags=$(arg --tags "$@"); [[ -z "$tags" ]] || echo "$tags" >"$state/users/$user/tags" ;;
  "iam add-user-to-group") echo "$group" >"$state/users/$user/group" ;;
  "iam remove-user-from-group") rm "$state/users/$user/group" ;;
  "iam list-groups-for-user") cat "$state/users/$user/group" 2>/dev/null; echo ;;
  "iam create-access-key")
    n=$(cat "$state/made" 2>/dev/null || echo 0); echo $((n + 1)) >"$state/made"
    id=$(printf 'AKIA%016d' "$n"); touch "$state/users/$user/keys/$id"
    printf '%s\t%s\n' "$id" "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY" ;;
  "iam list-access-keys") ls "$state/users/$user/keys" | tr '\n' ' '; echo ;;
  "iam delete-access-key") rm "$state/users/$user/keys/$(arg --access-key-id "$@")" ;;
  "iam delete-login-profile") exit 254 ;;
  "iam delete-user")
    [[ -z "$(ls "$state/users/$user/keys")" && ! -e "$state/users/$user/group" ]] || exit 254
    rm -r "$state/users/$user" ;;
  "iam list-users")
    prefix=$(arg --path-prefix "$@")
    for u in "$state/users/"*; do
      [[ -e "$u/path" && "$(cat "$u/path")" == "$prefix"* ]] && printf '%s ' "$(basename "$u")"
    done; echo ;;
  *) echo "the stand-in does not know $op" >&2; exit 2 ;;
esac
"#;

/// Like the `tr` on macOS, which goes on reading its input after a write fails, where the one
/// on Linux stops.
const MACOS_TR: &str = r#"#!/usr/bin/env bash
/usr/bin/tr "$@" | { cat 2>/dev/null; cat >/dev/null; }
"#;

fn fake_aws() -> tempfile::TempDir {
    stand_in::folder(&[
        ("aws", &FAKE_AWS.replace("$BUCKET", BUCKET)),
        ("tr", MACOS_TR),
    ])
}

fn start(state: &Path, args: &[&str]) -> crate::run::Child {
    stand_in::start(state, &stand_in::script("amazon/setup.sh"), args)
}

fn run(state: &Path, args: &[&str], typed: &str) -> Output {
    crate::run::finish(start(state, args), typed)
}

/// An existing register with two owner computers and one member.
fn existing(state: &Path) {
    fs::write(state.join("buckets"), format!("{BUCKET}\n")).unwrap();
    fs::create_dir_all(state.join("groups")).unwrap();
    fs::write(state.join("groups").join(format!("{BUCKET}-owners")), "").unwrap();
    for (user, place) in [
        ("o-first", "owners"),
        ("o-second", "owners"),
        ("m-member", "members"),
    ] {
        let dir = state.join("users").join(user);
        fs::create_dir_all(dir.join("keys")).unwrap();
        fs::write(dir.join("path"), format!("/{BUCKET}/{place}/")).unwrap();
        fs::write(dir.join("group"), format!("{BUCKET}-{place}")).unwrap();
        fs::write(dir.join("keys").join(format!("AKIAOLD{user}")), "").unwrap();
    }
}

fn users(state: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(state.join("users")) else {
        return Vec::new();
    };
    let mut users: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    users.sort();
    users
}

fn calls(state: &Path) -> String {
    fs::read_to_string(state.join("calls")).unwrap_or_default()
}

/// Every call the stand-in got, in order, and each user that is left with its keys and group.
fn what_happened(state: &Path) -> String {
    let mut left = String::new();
    for user in users(state) {
        let dir = state.join("users").join(&user);
        let keys: Vec<String> = fs::read_dir(dir.join("keys"))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        let group = fs::read_to_string(dir.join("group")).unwrap_or_default();
        left += &format!("{user}: keys {keys:?}, group {:?}\n", group.trim());
    }
    format!("calls:\n{}\nusers left:\n{left}", calls(state))
}

/// Nothing of a setup that stopped part-way is left.
fn assert_nothing_left(state: &Path) {
    let report = what_happened(state);
    assert_eq!(
        fs::read_to_string(state.join("buckets")).unwrap(),
        "",
        "{report}"
    );
    assert_eq!(
        fs::read_dir(state.join("groups")).unwrap().count(),
        0,
        "{report}"
    );
    assert_eq!(
        fs::read_dir(state.join("policies")).unwrap().count(),
        0,
        "{report}"
    );
    assert!(users(state).is_empty(), "{report}");
}

/// The setup code the run printed, and the owner computer its key belongs to.
fn printed(output: &Output, state: &Path) -> (RemoteLocation, String) {
    let setup = stand_in::setup_code(output, "register-setup2-");
    let Credential::S3AccessKey { access_key_id, .. } = &setup.credential else {
        panic!("not an S3 key");
    };
    let device = setup.device.clone().unwrap();
    let keys = state.join("users").join(&device).join("keys");
    assert!(keys.join(access_key_id).exists(), "{device}");
    assert_eq!(fs::read_dir(keys).unwrap().count(), 1);
    (setup.location, device)
}

#[test]
fn setup_makes_protected_storage_and_prints_a_code_for_one_owner_computer() {
    let state = fake_aws();
    let state = state.path();

    let output = run(state, &["eu-central-1"], "");

    let (location, device) = printed(&output, state);
    let register_core::store::Bucket::S3 { bucket, region, .. } = &location.bucket else {
        panic!("not Amazon storage");
    };
    assert_eq!(region.as_deref(), Some("eu-central-1"));
    assert_eq!(
        fs::read_to_string(state.join("buckets")).unwrap(),
        format!("{bucket}\n")
    );
    let owner = state.join("users").join(&device);
    assert_eq!(
        fs::read_to_string(owner.join("path")).unwrap().trim(),
        format!("/{bucket}/owners/")
    );
    assert_eq!(
        fs::read_to_string(owner.join("group")).unwrap().trim(),
        format!("{bucket}-owners")
    );
    let calls = calls(state);
    for setting in [
        "--versioning-configuration Status=Enabled",
        "\"NoncurrentDays\": 7",
        "\"AbortIncompleteMultipartUpload\": {\"DaysAfterInitiation\": 7}",
        "BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true",
        "ObjectOwnership=BucketOwnerEnforced",
        "\"NoTemporaryCredentials\"",
        "\"iam:PermissionsBoundary\"",
    ] {
        assert!(calls.contains(setting), "{setting}");
    }
}

#[test]
fn setup_stops_on_an_account_amazon_will_close_before_making_anything() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("plan"), "FREE\n").unwrap();

    let output = run(state, &["eu-central-1"], "");

    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("six months"), "{said}");
    assert!(!calls(state).contains("create-"));
}

#[test]
fn a_setup_that_stops_part_way_removes_what_it_made() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("fail"), "put-bucket-policy").unwrap();

    let output = run(state, &["eu-central-1"], "");

    assert!(!output.status.success(), "{}", what_happened(state));
    assert!(!String::from_utf8_lossy(&output.stdout).contains("register-setup"));
    assert_nothing_left(state);
}

#[cfg(unix)]
fn close_during(state: &Path, args: &[&str], operation: &str) {
    use std::process::Command;
    use std::time::{Duration, Instant};

    fs::write(state.join("hang"), operation).unwrap();
    let mut child = start(state, args);
    drop(child.stdin().take());
    let waiting = Instant::now();
    while !state.join("reached").exists() {
        if waiting.elapsed() > Duration::from_secs(30) {
            crate::run::stop(&mut child);
            panic!("the setup never reached {operation}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }

    drop(child.stdout().take());
    drop(child.stderr().take());
    let hang_up = Command::new("kill")
        .args(["-HUP", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(hang_up.success());
    fs::write(state.join("go"), "").unwrap();

    assert_eq!(crate::run::wait(&mut child).code(), Some(129));
}

#[cfg(unix)]
#[test]
fn closing_during_bucket_creation_removes_the_new_bucket() {
    let state = fake_aws();
    close_during(state.path(), &["us-east-1"], "create-bucket");
    assert_nothing_left(state.path());
}

#[cfg(unix)]
#[test]
fn closing_during_key_creation_removes_the_key_and_the_rest_of_setup() {
    let state = fake_aws();
    close_during(state.path(), &["eu-central-1"], "create-access-key");
    assert_nothing_left(state.path());
}

#[cfg(unix)]
#[test]
fn closing_while_adding_a_computer_removes_only_the_new_user() {
    let state = fake_aws();
    let state = state.path();
    existing(state);

    close_during(state, &["--add-device", BUCKET], "create-user");

    assert_eq!(users(state), ["m-member", "o-first", "o-second"]);
    assert!(!calls(state).contains("add-user-to-group"));
    assert!(!calls(state).contains("delete-bucket"));
}

#[test]
fn a_failed_bucket_creation_never_triggers_deletion() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("fail"), "create-bucket").unwrap();

    let output = run(state, &["eu-central-1"], "");

    assert!(!output.status.success());
    assert_eq!(calls(state).matches("s3api create-bucket --").count(), 3);
    assert!(!calls(state).contains("delete-"));
}

#[test]
fn north_virginia_stops_when_existing_storage_cannot_be_checked() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("fail"), "list-buckets").unwrap();

    let output = run(state, &["us-east-1"], "");

    assert!(!output.status.success());
    assert!(!calls(state).contains("create-bucket"));
    assert!(!calls(state).contains("delete-"));
}

#[test]
fn north_virginia_skips_names_the_account_already_owns() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("owned"), "").unwrap();

    let output = run(state, &["us-east-1"], "");

    assert!(!output.status.success());
    assert_eq!(calls(state).matches("s3api list-buckets --").count(), 3);
    assert!(!calls(state).contains("create-bucket"));
    assert!(!calls(state).contains("delete-"));
}

#[test]
fn a_group_name_collision_preserves_the_existing_group() {
    let state = fake_aws();
    let state = state.path();
    fs::write(state.join("group-collision"), "").unwrap();

    let output = run(state, &["eu-central-1"], "");

    assert!(!output.status.success());
    assert_eq!(fs::read_dir(state.join("groups")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(state.join("policies")).unwrap().count(), 0);
    assert!(!calls(state).contains("delete-group"));
}

#[test]
fn a_user_name_collision_leaves_the_existing_user_and_its_access_alone() {
    for args in [&["eu-central-1"][..], &["--add-device", BUCKET]] {
        let state = fake_aws();
        let state = state.path();
        existing(state);
        fs::write(state.join("user-collision"), "").unwrap();

        let output = run(state, args, "");

        assert!(!output.status.success());
        assert_eq!(users(state).len(), 4);
        assert!(!calls(state).contains("remove-user-from-group"));
        assert!(!calls(state).contains("delete-access-key"));
        assert!(!calls(state).contains("delete-user"));
        assert_eq!(
            fs::read_to_string(state.join("buckets")).unwrap(),
            format!("{BUCKET}\n")
        );
    }
}

#[test]
fn replacing_owner_access_ends_every_owner_computer_and_makes_one() {
    let state = fake_aws();
    let state = state.path();
    existing(state);

    let output = run(state, &["--replace-owner-access", BUCKET], "");

    let (_, device) = printed(&output, state);
    assert_eq!(users(state), ["m-member".to_owned(), device]);
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("Ended owner access on 2 computer(s)"),
        "{said}"
    );
}

#[test]
fn a_computer_gets_the_name_in_the_command_and_nothing_in_a_name_runs() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    let hostile = "$(touch pwned) `touch pwned` \"; touch pwned; '";
    let encoded = BASE64URL_NOPAD.encode(hostile.as_bytes());

    let named = run(state, &["--add-device", BUCKET, "--name", &encoded], "");
    let refused = run(state, &["--add-device", BUCKET, "--name", hostile], "");

    let (_, device) = printed(&named, state);
    let tags = fs::read_to_string(state.join("users").join(device).join("tags")).unwrap();
    assert_eq!(tags.trim(), format!("Key=register-name,Value={encoded}"));
    assert!(!refused.status.success());
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(said.contains("name in this command is damaged"), "{said}");
    assert_eq!(users(state).len(), 4);
    assert!(!state.join("pwned").exists());
}

#[test]
fn adding_a_computer_keeps_the_others() {
    let state = fake_aws();
    let state = state.path();
    existing(state);

    let output = run(state, &["--add-device", BUCKET], "");

    let (_, device) = printed(&output, state);
    let mut expected = vec![
        device,
        "m-member".to_owned(),
        "o-first".to_owned(),
        "o-second".to_owned(),
    ];
    expected.sort();
    assert_eq!(users(state), expected);
}

#[test]
fn without_a_bucket_the_owner_chooses_among_the_registers_of_the_account_and_confirms() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    let duo = "register-duo4a1b2c3";
    fs::write(
        state.join("buckets"),
        format!("{duo}\nunrelated\n{BUCKET}\n"),
    )
    .unwrap();
    fs::write(state.join("groups").join(format!("{duo}-owners")), "").unwrap();

    let declined = run(state, &["--replace-owner-access"], "2\nno\n");
    let kept = users(state);
    let chosen = run(state, &["--replace-owner-access"], "2\nyes\n");

    assert!(!declined.status.success());
    let said = String::from_utf8_lossy(&declined.stdout);
    assert!(said.contains("\"Band\""), "{said}");
    assert!(said.contains("every other computer"), "{said}");
    assert_eq!(kept, ["m-member", "o-first", "o-second"]);
    let (_, device) = printed(&chosen, state);
    assert_eq!(users(state), ["m-member".to_owned(), device]);
    let menu = String::from_utf8_lossy(&chosen.stderr);
    assert!(menu.contains(&format!("1) Duo[2J ({duo})")), "{menu}");
    assert!(menu.contains(&format!("2) Band ({BUCKET})")), "{menu}");
    assert!(!menu.contains("unrelated"), "{menu}");
    assert!(!menu.contains('\u{1b}'), "{menu}");
}

#[test]
fn storage_without_a_register_is_shown_but_not_offered_and_the_owner_still_chooses() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    let (duo, new) = ("register-duo4a1b2c3", "register-new4c3d4e5");
    fs::write(state.join("buckets"), format!("{duo}\n{new}\n{BUCKET}\n")).unwrap();
    for bucket in [duo, new] {
        fs::write(state.join("groups").join(format!("{bucket}-owners")), "").unwrap();
    }

    let chosen = run(state, &["--replace-owner-access"], "2\nyes\n");

    let (_, device) = printed(&chosen, state);
    assert_eq!(users(state), ["m-member".to_owned(), device]);
    let menu = String::from_utf8_lossy(&chosen.stderr);
    assert!(
        menu.contains(&format!("{new} holds no register yet")),
        "{menu}"
    );
    assert!(menu.contains(&format!("1) Duo[2J ({duo})")), "{menu}");
    assert!(menu.contains(&format!("2) Band ({BUCKET})")), "{menu}");
    assert!(!menu.contains("\n3) "), "{menu}");
}

#[test]
fn no_answer_to_which_register_changes_nothing() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    let duo = "register-duo4a1b2c3";
    fs::write(state.join("buckets"), format!("{duo}\n{BUCKET}\n")).unwrap();
    fs::write(state.join("groups").join(format!("{duo}-owners")), "").unwrap();

    let output = run(state, &["--replace-owner-access"], "");

    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("No register was chosen."), "{said}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("register-setup2-"));
    assert_eq!(users(state), ["m-member", "o-first", "o-second"]);
}

#[test]
fn replacing_owner_access_whose_computers_cannot_be_listed_changes_nothing() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    fs::write(state.join("fail"), "list-users").unwrap();

    let output = run(state, &["--replace-owner-access", BUCKET], "");

    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("owner access was not changed"), "{said}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("register-setup2-"));
    assert_eq!(users(state), ["m-member", "o-first", "o-second"]);
    assert!(state.join("users/o-first/keys/AKIAOLDo-first").exists());
}

#[test]
fn a_computer_whose_keys_cannot_be_listed_is_not_counted_as_ended() {
    let state = fake_aws();
    let state = state.path();
    existing(state);
    fs::write(state.join("fail"), "list-access-keys").unwrap();

    let output = run(state, &["--replace-owner-access", BUCKET], "");

    assert!(!output.status.success());
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("It was ended on 0 computer(s)"), "{said}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("register-setup2-"));
    assert_eq!(users(state), ["m-member", "o-first", "o-second"]);
}
