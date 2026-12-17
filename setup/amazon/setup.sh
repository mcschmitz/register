#!/usr/bin/env bash
# Run in AWS CloudShell. Creates a Register bucket and the identities that work with it, all named
# after the bucket, then prints the setup code to paste into the Register app.
# The app embeds this file in the command it asks the owner to paste (provision::amazon).
# Usage: bash setup.sh [region]
#        bash setup.sh --add-device [BUCKET]             (owner access for one more computer;
#                                                         without BUCKET, asks which register)
#        bash setup.sh --replace-owner-access [BUCKET]   (ends owner access on every computer and
#                                                         makes one new; without BUCKET, asks)
# Each also takes --name NAME: the computer's name, base64url without padding, as the app
# encodes it, so that nothing in it reaches the shell.
set -euo pipefail
umask 077
# When the terminal goes away, writing to it fails instead of ending the script before it cleans up.
trap '' PIPE

# How long deleted and replaced files are kept, in days.
DAYS_KEPT=7

say() { printf '\n%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }

# The name, exactly as the app encodes it: text of at most 100 bytes, not only spaces, with no
# control characters.
valid_name() {
  [[ "$1" =~ ^[A-Za-z0-9_-]{1,136}$ ]] && python3 -c '
import base64, sys, unicodedata
encoded = sys.argv[1]
try:
    name = base64.urlsafe_b64decode(encoded + "=" * (-len(encoded) % 4)).decode("utf-8")
except ValueError:
    sys.exit(1)
again = base64.urlsafe_b64encode(name.encode()).decode().rstrip("=")
plain = name.strip() and all(unicodedata.category(c) != "Cc" for c in name)
sys.exit(0 if again == encoded and len(name.encode()) <= 100 and plain else 1)
' "$1"
}

name=""
arguments=()
while [[ $# -gt 0 ]]; do
  if [[ "$1" == --name ]]; then
    if [[ $# -lt 2 ]] || ! valid_name "$2"; then
      fail "The computer's name in this command is damaged. Copy the command from the Register app again."
    fi
    name=$2
    shift 2
  else
    arguments+=("$1")
    shift
  fi
done
set -- "${arguments[@]+"${arguments[@]}"}"

# The app parses this in crates/register-core/src/provision/setup.rs; codes for Amazon are format 2.
setup_code() { # setup_code BUCKET REGION KEY_ID SECRET DEVICE
  python3 - "$@" <<'PY'
import base64, json, sys, zlib
bucket, region, key_id, secret, device = sys.argv[1:]
payload = {"provider": "s3", "bucket": bucket, "region": region, "access_key_id": key_id,
           "secret_access_key": secret, "device": device}
packed = zlib.compress(json.dumps(payload, separators=(",", ":")).encode(), 9)
print("register-setup2-" + base64.b32encode(packed).decode().rstrip("=").lower())
PY
}

random_name() {
  python3 -c 'import secrets, string, sys
print("".join(secrets.choice(string.ascii_lowercase + string.digits) for _ in range(int(sys.argv[1]))))' "$1"
}

signed_in() {
  account=$(aws sts get-caller-identity --query Account --output text 2>/dev/null) && [[ -n "$account" ]] ||
    fail "CloudShell is not signed in. Reload the page and try again."
}

# Amazon closes an account on its free plan after six months or once its credits are used up, and
# deletes what it holds some time later. An older account has no plan record, which is fine.
check_plan() {
  local plan
  if plan=$(aws freetier get-account-plan-state --region us-east-1 --query accountPlanType --output text 2>&1); then
    if [[ "$plan" == FREE ]]; then
      fail "This Amazon account is on the free plan. Amazon closes such an account after six months, or sooner once its credits are used up, and later deletes everything in it, your files included. Upgrade the account in the Billing console (upgrading costs nothing by itself), then run this again."
    fi
  elif ! grep -q ResourceNotFoundException <<<"$plan"; then
    echo "Could not check this account's plan. If it is on the free plan, Amazon closes it after six months and deletes your files later; upgrade it in the Billing console."
  fi
}

valid_bucket() { [[ "$1" =~ ^register-[a-z0-9]{6,40}$ ]]; }

# The name of the register in storage $1, without anything a terminal would act on, or nothing when
# it cannot be read. Fails when the storage holds no register: register.json is not in it.
register_name() {
  local json="" listed
  if ! json=$(aws s3 cp "s3://$1/register.json" - 2>/dev/null); then
    if listed=$(aws s3api list-objects-v2 --bucket "$1" --prefix register.json \
        --query "Contents[?Key=='register.json'].Key" --output text 2>/dev/null) && [[ "$listed" != register.json ]]; then
      return 1
    fi
  fi
  python3 -c '
import json, sys
try:
    name = str(json.load(sys.stdin)["name"])
except Exception:
    name = ""
print("".join(c for c in name if c.isprintable())[:60])
' <<<"$json"
}

# One of this account's registers, and its name: buckets the setup made, recognised by their owners
# group, that hold a register. Asks which one when there are several.
find_storage() {
  local buckets bucket name
  local found=() names=()
  buckets=$(aws s3api list-buckets --query 'Buckets[].Name' --output text 2>/dev/null) ||
    fail "The buckets of this account could not be listed. Reload the page and try again."
  for bucket in $buckets; do
    valid_bucket "$bucket" || continue
    aws iam get-group --group-name "$bucket-owners" >/dev/null 2>&1 || continue
    if name=$(register_name "$bucket"); then
      found+=("$bucket")
      names+=("$name")
    else
      say "Register storage $bucket holds no register yet, so there is nothing in it to open." >&2
    fi
  done
  case ${#found[@]} in
    0) fail "No register was found in this Amazon account. Check that you are signed in to the account that set up the register." ;;
    1) storage="${found[0]}" storage_name="${names[0]}" ;;
    *)
      say "Which register? Type its number:" >&2
      local choices=() choice="" i
      for i in "${!found[@]}"; do choices+=("${names[$i]:-(name unreadable)} (${found[$i]})"); done
      select choice in "${choices[@]}"; do [[ -n "$choice" ]] && break; done
      [[ -n "$choice" ]] || fail "No register was chosen. Nothing was changed."
      storage="${found[$((REPLY - 1))]}" storage_name="${names[$((REPLY - 1))]}" ;;
  esac
}

region_of() {
  local region
  region=$(aws s3api get-bucket-location --bucket "$1" --query LocationConstraint --output text 2>/dev/null) ||
    fail "Register storage $1 was not found. Check that you are signed in to the account that set up the register."
  [[ "$region" == None || -z "$region" ]] && region=us-east-1
  echo "$region"
}

# A new identity for one of the owner's computers, named --name if given, with one key, and the
# setup code for it.
add_device() { # add_device BUCKET REGION
  local bucket=$1 region=$2 device key_id secret tags=()
  device=$(random_name 10)
  [[ -n "$name" ]] && tags=(--tags "Key=register-name,Value=$name")
  create made_user "o-$device" iam create-user --user-name "o-$device" --path "/$bucket/owners/" "${tags[@]+"${tags[@]}"}"
  aws iam add-user-to-group --user-name "o-$device" --group-name "$bucket-owners"
  [[ -n "$work" ]] || work=$(mktemp -d)
  # Not in $(...): the shell runs a trap only after a plain command ends, so a run stopped here
  # still finds the key and removes it.
  aws iam create-access-key --user-name "o-$device" \
    --query 'AccessKey.[AccessKeyId,SecretAccessKey]' --output text >"$work/key"
  read -r key_id secret <"$work/key" || true
  rm -f "$work/key"
  [[ -n "$secret" ]] || fail "The key for this computer could not be made. Run this again."
  code=$(setup_code "$bucket" "$region" "$key_id" "$secret" "o-$device")
}

# Takes a user's keys, groups and the user itself away, so that its key stops working. Tries every
# step even when one fails, so the clean-up after a stopped run removes all it can.
remove_user() { # remove_user USER
  local key group
  for key in $(aws iam list-access-keys --user-name "$1" --query 'AccessKeyMetadata[].AccessKeyId' --output text); do
    aws iam delete-access-key --user-name "$1" --access-key-id "$key"
  done
  for group in $(aws iam list-groups-for-user --user-name "$1" --query 'Groups[].GroupName' --output text); do
    aws iam remove-user-from-group --user-name "$1" --group-name "$group"
  done
  aws iam delete-login-profile --user-name "$1" 2>/dev/null || true
  aws iam delete-user --user-name "$1"
}

# Like remove_user, but stops at the first step that fails, so that an owner computer counts as
# ended only once it is gone.
end_owner_computer() { # end_owner_computer USER
  local keys groups key group
  keys=$(aws iam list-access-keys --user-name "$1" --query 'AccessKeyMetadata[].AccessKeyId' --output text) || return
  for key in $keys; do
    aws iam delete-access-key --user-name "$1" --access-key-id "$key" || return
  done
  groups=$(aws iam list-groups-for-user --user-name "$1" --query 'Groups[].GroupName' --output text) || return
  for group in $groups; do
    aws iam remove-user-from-group --user-name "$1" --group-name "$group" || return
  done
  aws iam delete-login-profile --user-name "$1" 2>/dev/null || true
  aws iam delete-user --user-name "$1"
}

print_code() {
  say "$1 Keep it to yourself: whoever has it can open your register as its owner. Close this window afterwards."
  echo
  echo "$code"
  echo
}

owner_storage() { # owner_storage BUCKET-OR-EMPTY CONFIRMATION
  bucket="$1"
  signed_in
  if [[ -z "$bucket" ]]; then
    local storage storage_name
    find_storage
    bucket="$storage"
    if [[ -n "$2" ]]; then
      if [[ -n "$storage_name" ]]; then
        say "Register storage $bucket holds the register \"$storage_name\"."
      else
        say "Register storage $bucket holds a register whose name cannot be read."
      fi
      echo "$2"
      local answer=""
      read -r -p "Type yes to go on: " answer || true
      [[ "$answer" == yes ]] || fail "Nothing was changed."
    fi
  fi
  valid_bucket "$bucket" || fail "\"$bucket\" is not the name of Register storage. Copy the command from the Register app again."
  aws iam get-group --group-name "$bucket-owners" >/dev/null 2>&1 ||
    fail "Register's owner access for storage $bucket was not found. Check that you are signed in to the account that set up this register."
  region=$(region_of "$bucket")
}

work=""
made_bucket=""
made_user=""
member_policy=""
owner_policy=""
member_group=""
owner_group=""
finished=false
creating=false
pending=""

interrupt() {
  if $creating; then pending=$1; else exit "$1"; fi
}

# Bash can run a pending trap as soon as aws returns, before the next assignment.
create() { # create VARIABLE NAME SERVICE OPERATION ...
  local variable=$1 resource=$2 status=0
  shift 2
  creating=true
  aws "$@" >/dev/null || status=$?
  if [[ $status == 0 ]]; then printf -v "$variable" '%s' "$resource"; fi
  creating=false
  [[ -z "$pending" ]] || exit "$pending"
  return "$status"
}

remove_group_and_policy() {
  if [[ -n "$1" ]]; then
    aws iam detach-group-policy --group-name "$1" --policy-arn "$2"
    aws iam delete-group --group-name "$1"
  fi
  if [[ -n "$2" ]]; then aws iam delete-policy --policy-arn "$2"; fi
}

# A run that stops before its setup code is printed removes what it made, so no key is left that
# nobody holds.
undo() {
  local status=$?
  set +e
  trap - EXIT
  trap '' HUP INT TERM
  if ! $finished && [[ -n "$made_bucket$made_user" ]]; then
    printf '\n%s\n' "Stopped before the end. Removing what it made ..." >&2
    if [[ -n "$made_user" ]]; then remove_user "$made_user" >/dev/null 2>&1; fi
    if [[ -n "$made_bucket" ]]; then
      remove_group_and_policy "$member_group" "$member_policy" >/dev/null 2>&1
      remove_group_and_policy "$owner_group" "$owner_policy" >/dev/null 2>&1
      aws s3api delete-bucket --bucket "$made_bucket" --region "$region" >/dev/null 2>&1
    fi
  fi
  [[ -z "$work" ]] || rm -rf "$work"
  exit "$status"
}
trap undo EXIT
trap 'interrupt 129' HUP
trap 'interrupt 130' INT
trap 'interrupt 143' TERM

if [[ "${1:-}" == --add-device ]]; then
  owner_storage "${2:-}" ""
  say "Adding owner access for one more computer ..."
  add_device "$bucket" "$region"
  echo "Your other computers keep their owner access. The files, the storage settings and the people with access were not changed."
  print_code "Copy the whole setup code below into Register under \"Open a register you own\" on the new computer."
  finished=true
  exit
fi

if [[ "${1:-}" == --replace-owner-access ]]; then
  owner_storage "${2:-}" "Going on ends Register's owner access to it on every other computer: only the computer you paste the new code into will be the owner's."
  owners=$(aws iam list-users --path-prefix "/$bucket/owners/" --query 'Users[].UserName' --output text) ||
    fail "The computers with owner access could not be listed, so owner access was not changed. Run this again."
  say "Ending owner access on every computer ..."
  removed=0
  for user in $owners; do
    end_owner_computer "$user" ||
      fail "Owner access could not be ended on every computer. It was ended on $removed computer(s), and no new setup code was made. Run this again."
    removed=$((removed + 1))
  done
  add_device "$bucket" "$region"
  say "Done. What changed:"
  echo "- Ended owner access on $removed computer(s). Setup codes printed before no longer work."
  echo "- Made owner access for one computer, in the setup code below."
  echo "Your files, the storage settings and the people with access were not changed."
  print_code "Copy the whole setup code below into Register: in the register's Settings under \"Replace owner access\", or under \"Open a register you own\" on a computer that does not have it."
  finished=true
  exit
fi

region="${1:-}"
if [[ -z "$region" ]]; then
  say "Where should your files be stored? Pick the place closest to you and the people you share with."
  select _ in "Europe (Ireland)" "Europe (Frankfurt)" "North America (N. Virginia)" "Asia (Tokyo)" "Australia (Sydney)"; do
    case "$REPLY" in
      1) region=eu-west-1 ;;
      2) region=eu-central-1 ;;
      3) region=us-east-1 ;;
      4) region=ap-northeast-1 ;;
      5) region=ap-southeast-2 ;;
      *) continue ;;
    esac
    break
  done
fi
[[ "$region" =~ ^[a-z0-9-]{1,30}$ ]] || fail "\"$region\" is not a region. Copy the command from the Register app again."

signed_in
check_plan

work=$(mktemp -d)
bucket=""

say "Creating storage in $region ..."
for _ in 1 2 3; do
  bucket="register-$(random_name 12)"
  location=()
  if [[ "$region" == us-east-1 ]]; then
    # Here S3 also reports success for a bucket this account already owns.
    owned=$(aws s3api list-buckets --query "Buckets[?Name=='$bucket'].Name" --output text) ||
      fail "Could not check which storage you already own. Nothing was changed."
    [[ -z "$owned" ]] || continue
  else
    location=(--create-bucket-configuration "LocationConstraint=$region")
  fi
  create made_bucket "$bucket" s3api create-bucket --bucket "$bucket" --region "$region" \
    "${location[@]+"${location[@]}"}" 2>/dev/null && break
done
[[ -n "$made_bucket" ]] || fail "The storage could not be made in $region. Run this again."
aws s3api put-public-access-block --bucket "$bucket" --region "$region" --public-access-block-configuration \
  BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
aws s3api put-bucket-ownership-controls --bucket "$bucket" --region "$region" \
  --ownership-controls 'Rules=[{ObjectOwnership=BucketOwnerEnforced}]'
aws s3api put-bucket-versioning --bucket "$bucket" --region "$region" --versioning-configuration Status=Enabled
cat >"$work/lifecycle.json" <<JSON
{"Rules": [{"ID": "register", "Status": "Enabled", "Filter": {},
  "NoncurrentVersionExpiration": {"NoncurrentDays": $DAYS_KEPT},
  "Expiration": {"ExpiredObjectDeleteMarker": true},
  "AbortIncompleteMultipartUpload": {"DaysAfterInitiation": 7}}]}
JSON
aws s3api put-bucket-lifecycle-configuration --bucket "$bucket" --region "$region" \
  --lifecycle-configuration "file://$work/lifecycle.json"

say "Giving the Register app its own limited access ..."
python3 - "$work" "$account" "$bucket" <<'PY'
import json, os, sys
work, account, bucket = sys.argv[1:]
iam = f"arn:aws:iam::{account}"
arn = f"arn:aws:s3:::{bucket}"
files = ["s3:GetObject", "s3:PutObject", "s3:DeleteObject", "s3:AbortMultipartUpload",
         "s3:ListMultipartUploadParts"]
reads = ["s3:ListBucket", "s3:ListBucketMultipartUploads", "s3:GetBucketVersioning",
         "s3:GetLifecycleConfiguration", "s3:GetBucketPublicAccessBlock",
         "s3:GetBucketOwnershipControls", "s3:GetBucketPolicy"]
members = f"{iam}:user/{bucket}/members/*"
owners = f"{iam}:user/{bucket}/owners/*"
member_policy = f"{iam}:policy/{bucket}/{bucket}-member-files"
# Each member's rights, and the boundary every member is created with.
member = {"Version": "2012-10-17", "Statement": [
    {"Sid": "Files", "Effect": "Allow", "Action": files, "Resource": f"{arn}/*"},
    {"Sid": "List", "Effect": "Allow", "Action": "s3:ListBucket", "Resource": arn},
]}
# Each owner computer's rights: files, members, and ending other owner computers. Nothing that
# makes owner access: no users or keys in the owners path, no joining the owners group.
owner = {"Version": "2012-10-17", "Statement": [
    {"Sid": "Files", "Effect": "Allow", "Action": files, "Resource": f"{arn}/*"},
    {"Sid": "BucketReads", "Effect": "Allow", "Action": reads, "Resource": arn},
    {"Sid": "MakeMembers", "Effect": "Allow", "Resource": members,
     "Action": ["iam:CreateUser", "iam:PutUserPermissionsBoundary"],
     "Condition": {"StringEquals": {"iam:PermissionsBoundary": member_policy}}},
    {"Sid": "NameMembers", "Effect": "Allow", "Action": "iam:TagUser", "Resource": members},
    {"Sid": "MemberKeys", "Effect": "Allow", "Resource": members,
     "Action": ["iam:CreateAccessKey", "iam:ListAccessKeys", "iam:DeleteAccessKey",
                "iam:ListUserTags", "iam:GetUser", "iam:DeleteUser"]},
    {"Sid": "MembersGroup", "Effect": "Allow", "Resource": f"{iam}:group/{bucket}/{bucket}-members",
     "Action": ["iam:AddUserToGroup", "iam:RemoveUserFromGroup", "iam:GetGroup"]},
    {"Sid": "EndOwnerDevices", "Effect": "Allow", "Resource": owners,
     "Action": ["iam:ListAccessKeys", "iam:DeleteAccessKey", "iam:ListUserTags", "iam:GetUser",
                "iam:DeleteUser"]},
    {"Sid": "OwnersGroup", "Effect": "Allow", "Resource": f"{iam}:group/{bucket}/{bucket}-owners",
     "Action": ["iam:RemoveUserFromGroup", "iam:GetGroup"]},
    {"Sid": "CheckItself", "Effect": "Allow", "Action": "iam:SimulatePrincipalPolicy",
     "Resource": f"{iam}:user/{bucket}/owners/${{aws:username}}"},
]}
# No key of this register may use temporary credentials or change the bucket's settings, even if
# someone gives it more rights later. Only the account itself can.
register_users = f"{iam}:user/{bucket}/*"
bucket_policy = {"Version": "2012-10-17", "Statement": [
    {"Sid": "OnlyTls", "Effect": "Deny", "Principal": "*", "Action": "s3:*",
     "Resource": [arn, f"{arn}/*"], "Condition": {"Bool": {"aws:SecureTransport": "false"}}},
    {"Sid": "NoTemporaryCredentials", "Effect": "Deny", "Principal": "*", "Action": "s3:*",
     "Resource": [arn, f"{arn}/*"],
     "Condition": {"ArnLike": {"aws:PrincipalArn": register_users},
                   "Null": {"aws:TokenIssueTime": "false"}}},
    {"Sid": "OnlyFiles", "Effect": "Deny", "Principal": "*", "NotAction": files + reads,
     "Resource": [arn, f"{arn}/*"],
     "Condition": {"ArnLike": {"aws:PrincipalArn": register_users}}},
]}
for name, doc in [("member", member), ("owner", owner), ("bucket-policy", bucket_policy)]:
    with open(os.path.join(work, name + ".json"), "w") as f:
        json.dump(doc, f)
PY
policy_path="arn:aws:iam::$account:policy/$bucket"
create member_policy "$policy_path/$bucket-member-files" iam create-policy --policy-name "$bucket-member-files" \
  --path "/$bucket/" --policy-document "file://$work/member.json"
create owner_policy "$policy_path/$bucket-owner" iam create-policy --policy-name "$bucket-owner" \
  --path "/$bucket/" --policy-document "file://$work/owner.json"
create member_group "$bucket-members" iam create-group --group-name "$bucket-members" --path "/$bucket/"
create owner_group "$bucket-owners" iam create-group --group-name "$bucket-owners" --path "/$bucket/"
aws iam attach-group-policy --group-name "$bucket-members" --policy-arn "$member_policy"
aws iam attach-group-policy --group-name "$bucket-owners" --policy-arn "$owner_policy"
aws s3api put-bucket-policy --bucket "$bucket" --region "$region" --policy "file://$work/bucket-policy.json"

add_device "$bucket" "$region"
print_code "Done. Copy the whole setup code below into the Register app."
finished=true
