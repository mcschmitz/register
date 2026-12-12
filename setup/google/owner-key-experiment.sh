#!/usr/bin/env bash
# An experiment, not part of Register's setup. It answers whether Register's owner key can be
# narrowed at Google, with one PASS, FAIL or UNCLEAR line per test. See "Narrowing the owner key"
# in the README next to this file. Run it once in Google Cloud Shell, signed in as yourself:
#   bash owner-key-experiment.sh
# It works only inside a throwaway project it creates, and deletes that project when it ends.
set -euo pipefail
umask 077

version=2
region=us-central1
# Google says access changes usually apply within a minute or two and can take up to 7 minutes.
apply_wait=600

say() { printf '\n%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }
now() { date +%s; }

for tool in gcloud python3 curl; do
  command -v "$tool" >/dev/null || fail "This needs $tool. Run it in Google Cloud Shell."
done
# Used only inside the deny policy below; never printed.
owner=$(gcloud config get-value account 2>/dev/null || true)
[[ -n "$owner" ]] || fail "Cloud Shell is not signed in. Reload the page and allow Cloud Shell to use your account."
case "$owner" in
  *.gserviceaccount.com) fail "Cloud Shell is signed in as a service account. Sign in as yourself." ;;
esac

run=$(LC_ALL=C tr -dc 'a-z0-9' </dev/urandom | head -c 8 || true)
[[ ${#run} -eq 8 ]] || fail "Could not make a random name."
project="register-experiment-$run"
bucket="$project"
deny_bucket="$project-deny"

cat <<EOF

This experiment finds out whether Register's owner key can be limited further at Google.
It will:
- create a new, empty Google Cloud project named $project, only for this test,
  and link it to your billing account (Google needs one before it stores files);
- create two empty storage buckets, test accounts with keys, and a few tiny test files;
- try what each test account can and cannot do, and print PASS, FAIL or UNCLEAR for each test;
- delete that project when it ends, also after an error or Ctrl-C.
It touches none of your other projects, and it prints no keys.

The cost is negligible: a few kilobytes stored for about an hour and a few hundred requests,
well under one cent.
It usually takes 30 to 45 minutes and at most about 90, mostly waiting for Google to apply access
changes. Keep this Cloud Shell tab open until it ends.

Google keeps a deleted project for 30 days before removing it for good. Until then it costs
nothing but counts toward the number of projects your account may have.
EOF
read -r -p "Type yes to start: " answer
[[ "$answer" == yes ]] || fail "Stopped. Nothing was created."

work=$(mktemp -d)
chmod 700 "$work"
mkdir "$work/keys"
printf 'hello\n' >"$work/hello.txt"
started=$(now)
attempted=false

# True only for the project this run created: it carries this run's random label.
ours() {
  [[ $(gcloud projects describe "$project" --format='value(labels.register-experiment)' 2>/dev/null || true) == "$run" ]]
}

report() {
  [[ -s "$work/results" ]] || return 0
  say "Copy everything between the two lines below and send it back. It holds nothing secret."
  echo "----- Register owner key experiment, from here -----"
  echo "script version $version, run $(date -u +%Y-%m-%dT%H:%MZ), took $((($(now) - started) / 60)) min"
  echo "throwaway project $project; organization: ${organization:-unknown}"
  cat "$work/results"
  echo "----- to here -----"
}

cleanup() {
  local status=$?
  set +e
  trap - EXIT
  # Neither a second Ctrl-C nor a lost terminal may stop the project from being deleted.
  trap '' INT TERM HUP
  report
  if $attempted && ours; then
    say "Deleting the throwaway project $project and everything in it. Please wait ..."
    if gcloud projects delete "$project" --quiet >/dev/null 2>&1; then
      echo "Deleted. Google keeps it for 30 days, then removes it for good."
    else
      echo "It could not be deleted. Delete it yourself: gcloud projects delete $project"
    fi
  fi
  rm -rf "$work"
  echo "Removed the temporary folder with the test keys."
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
# Once the terminal is gone, writing to it must fail quietly instead of ending the run before the
# trap above has deleted the project.
trap '' PIPE

record() { # VERDICT ID SENTENCE [DETAIL]
  local line
  line=$(printf '%-7s %-3s %s' "$1" "$2" "$3")
  [[ -z "${4:-}" ]] || line="$line ($4)"
  printf '%s\n' "$line"
  printf '%s\n' "$line" >>"$work/results"
}

# The kind of the last error, never its text: Google's messages can name accounts.
error_class() {
  local found
  found=$(grep -o -E "PERMISSION_DENIED|NOT_FOUND|FAILED_PRECONDITION|INVALID_ARGUMENT|ALREADY_EXISTS|UNAUTHENTICATED|RESOURCE_EXHAUSTED|SERVICE_DISABLED|UNAVAILABLE|DEADLINE_EXCEEDED|INTERNAL|invalid_grant|invalid_client|unauthorized_client|Invalid JWT Signature|account not found|Could not read json file|timed out|Connection reset|AccessDenied|PreconditionFailed|HTTPError [0-9]{3}|HTTP [0-9]{3}|Permission '[a-zA-Z0-9.]+'" "$work/err" 2>/dev/null |
    awk '!seen[$0]++' 2>/dev/null | head -n 3 | paste -s -d ' ' - || true)
  if grep -q -i 'deny polic' "$work/err" 2>/dev/null; then
    found="$found, by a deny policy"
  fi
  printf '%s' "${found:-unrecognised error}"
}

# Google's message for the last error, for finding the cause of a stop: your account's address is
# blanked out, anything shaped like a key or a token is hidden, and lines naming a private key are
# left out. The message comes from gcloud's error output, never from a key file.
show_error() {
  [[ -s "$work/err" ]] || return 0
  printf '\n%s\n' "Google's own message, to find the cause. It is not part of the block to send back, and it may name the test accounts:"
  python3 - "$work/err" "$owner" <<'PY'
import re, sys
text = open(sys.argv[1], errors="replace").read()
text = re.sub(re.escape(sys.argv[2]), "<your account>", text, flags=re.IGNORECASE)
secrets = [
    (re.compile(r"ya29\.[A-Za-z0-9._-]+"), "<hidden>"),  # access token
    (re.compile(r"Bearer\s+\S+"), "Bearer <hidden>"),
    (re.compile(r"[A-Za-z0-9+/=]{60,}"), "<hidden>"),  # base64, as in a key
    (re.compile(r"[A-Za-z0-9_-]{40,}"), "<hidden>"),  # URL-safe base64, as in a signed token
]
lines = []
for line in text.splitlines():
    if not line.strip() or re.search(r"PRIVATE KEY|private_key", line):
        continue
    for pattern, replacement in secrets:
        line = pattern.sub(replacement, line)
    lines.append(line)
for line in lines[-20:]:
    print("    " + line)
PY
}

# Stops the run when the test project cannot be set up; the trap still cleans up.
stop() {
  record UNCLEAR SET "$1" "$(error_class)"
  show_error
  exit 1
}

refused() {
  grep -q -E 'PERMISSION_DENIED|HTTPError 403|HTTP 403|AccessDenied' "$work/err" 2>/dev/null
}

try() { "$@" >"$work/out" 2>"$work/err"; }

# Tries CMD every 15 seconds until it succeeds or DEADLINE (seconds since 1970) has passed.
# Sets waited to the seconds it took.
until_ok() {
  local deadline=$1 from told=false
  shift
  from=$(now)
  until try "$@"; do
    if [[ $(now) -ge $deadline ]]; then
      waited=$(($(now) - from))
      return 1
    fi
    if ! $told; then
      echo "        waiting for Google, at most $(((deadline - $(now) + 59) / 60)) min ..."
      told=true
    fi
    sleep 15
  done
  waited=$(($(now) - from))
}

later() { echo $(($(now) + $1)); }
# The later of DEADLINE and two minutes from now: what is left of a shared wait, but a fair try.
at_least() {
  local soon
  soon=$(later 120)
  if [[ $1 -gt $soon ]]; then echo "$1"; else echo "$soon"; fi
}

email() { printf '%s@%s.iam.gserviceaccount.com' "$1" "$project"; }
sa() { printf 'serviceAccount:%s' "$(email "$1")"; }
role() { printf 'projects/%s/roles/%s' "$project" "$1"; }

# Runs gcloud as the test account NAME with its key, in a gcloud configuration of its own inside
# the temporary folder, so your own Cloud Shell sign-in is neither used nor changed. Settings
# that would pick an account or a token over the configuration's are left out.
as() {
  local name=$1
  shift
  env -u CLOUDSDK_CORE_ACCOUNT -u CLOUDSDK_AUTH_ACCESS_TOKEN_FILE \
    -u CLOUDSDK_AUTH_IMPERSONATE_SERVICE_ACCOUNT CLOUDSDK_CONFIG="$work/gcloud-$name" \
    gcloud --quiet --verbosity=error "$@"
}

# Signing in fetches a token from Google at once.
activate() { # NAME CONFIG
  as "$2" auth activate-service-account --key-file="$work/keys/$1.json"
}

# Stops the run unless configuration CONFIG acts as test account NAME: otherwise its calls would
# run as you and mean nothing.
check_identity() { # NAME CONFIG
  local active
  active=$(as "$2" auth list --filter=status:ACTIVE --format='value(account)' 2>/dev/null || true)
  if [[ "$active" != "$(email "$1")" ]]; then
    : >"$work/err"
    stop "A test configuration does not act as test account $1, so its results would mean nothing."
  fi
}

# Signs NAME in with its key file, in configuration CONFIG (or NAME). Google can take a minute or
# two to accept a key it has just made.
sign_in() { # NAME [CONFIG]
  local config=${2:-$1}
  until_ok "$(later 300)" activate "$1" "$config" ||
    stop "Could not sign in test account $1 with its key."
  check_identity "$1" "$config"
}

# Writes an access token for NAME as a header line to FILE, for curl. Never printed.
token_for() {
  { printf 'Authorization: Bearer '; as "$1" auth print-access-token; } >"$2"
}

# A REST call with the token in AUTH_FILE. Succeeds on a 2xx answer; the body is in
# $work/body, the response headers in $work/headers.
http() { # AUTH_FILE METHOD URL [curl options ...]
  local auth=$1 method=$2 url=$3 code
  shift 3
  code=$(curl -sS -o "$work/body" -D "$work/headers" -w '%{http_code}' -X "$method" \
    -H @"$auth" "$@" "$url" 2>"$work/curl-err") || code=000
  [[ $code == 2* ]] && return 0
  { printf 'HTTP %s\n' "$code"; cat "$work/body" "$work/curl-err"; } >&2
  return 1
}

make_condition() { # FILE TITLE EXPRESSION, for --condition-from-file
  python3 - "$1" "$2" "$3" <<'PY'
import json, sys
with open(sys.argv[1], "w") as f:
    json.dump({"title": sys.argv[2], "expression": sys.argv[3]}, f)
PY
}

# The grants below fail after LIMIT seconds (default 180: a new account can take that long to
# appear). The ones under test pass a shorter limit and record a refusal instead of stopping.
grant_project() { # MEMBER ROLE [CONDITION_FILE [LIMIT]]
  local condition=--condition=None
  if [[ -n "${3:-}" ]]; then condition="--condition-from-file=$3"; fi
  until_ok "$(later "${4:-180}")" gcloud projects add-iam-policy-binding "$project" \
    --member="$1" --role="$2" "$condition" --quiet
}

grant_bucket() { # BUCKET MEMBER ROLE [CONDITION_FILE [LIMIT]]
  local condition=--condition=None
  if [[ -n "${4:-}" ]]; then condition="--condition-from-file=$4"; fi
  until_ok "$(later "${5:-180}")" gcloud storage buckets add-iam-policy-binding "gs://$1" \
    --member="$2" --role="$3" "$condition" --quiet
}

grant_account() { # ACCOUNT MEMBER ROLE: a grant on one service account only
  until_ok "$(later 180)" gcloud iam service-accounts add-iam-policy-binding "$(email "$1")" \
    --project="$project" --member="$2" --role="$3" --condition=None --quiet
}

make_role() { # ID PERMISSIONS
  until_ok "$(later 120)" gcloud iam roles create "$1" --project="$project" --stage=GA \
    --title="Experiment $1" --permissions="$2" --quiet || stop "Could not create role $1."
}

# As ACTOR, creates a key for TARGET and, as you, deletes it again at once.
key_for() { # ACTOR TARGET
  rm -f "$work/made.json"
  as "$1" iam service-accounts keys create "$work/made.json" --iam-account="$(email "$2")" \
    --project="$project" || return 1
  local id
  id=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["private_key_id"])' "$work/made.json")
  rm -f "$work/made.json"
  gcloud iam service-accounts keys delete "$id" --iam-account="$(email "$2")" \
    --project="$project" --quiet >/dev/null 2>&1 || true
}

# Which of PERMISSIONS ACTOR holds on the service account TARGET, asked the way the app asks.
rights_on_account() { # ACTOR TARGET PERMISSION ...
  local actor=$1 target=$2 body
  shift 2
  token_for "$actor" "$work/auth" || return 1
  body=$(python3 -c 'import json, sys; print(json.dumps({"permissions": sys.argv[1:]}))' "$@")
  http "$work/auth" POST \
    "https://iam.googleapis.com/v1/projects/$project/serviceAccounts/$(email "$target"):testIamPermissions" \
    -H 'Content-Type: application/json' --data "$body" || return 1
  python3 -c 'import json, sys; print(" ".join(json.load(open(sys.argv[1])).get("permissions", [])))' "$work/body"
}

yes_no() { # PERMISSION HELD_LIST
  case " $2 " in *" $1 "*) echo yes ;; *) echo no ;; esac
}

# Uploads a small file as NAME the way the app does: only if nothing is there yet.
put_new_file() {
  token_for "$1" "$work/auth-put" || return 1
  http "$work/auth-put" PUT "https://storage.googleapis.com/$bucket/experiment/from-$1-$(now).txt" \
    -H 'x-goog-if-generation-match: 0' --data-binary @"$work/hello.txt"
}

# Everything the app's store does with the owner key, done as the narrow owner key: read the
# bucket's settings, upload only if absent, list, read, upload in parts, abort such an upload,
# delete. step names the call that failed.
file_work() {
  local base="https://storage.googleapis.com/$bucket" upload etag
  step="get a token"
  token_for slot-admin "$work/auth-files" || return 1
  step="read the bucket's settings"
  http "$work/auth-files" GET \
    "https://storage.googleapis.com/storage/v1/b/$bucket?fields=iamConfiguration,softDeletePolicy,lifecycle" || return 1
  step="upload a file only if absent"
  http "$work/auth-files" PUT "$base/experiment/owner.txt" -H 'x-goog-if-generation-match: 0' \
    --data-binary @"$work/hello.txt" || return 1
  step="list files"
  http "$work/auth-files" GET "$base?list-type=2&prefix=experiment/" || return 1
  step="read a file"
  http "$work/auth-files" GET "$base/experiment/owner.txt" || return 1
  step="start an upload in parts"
  http "$work/auth-files" POST "$base/experiment/big?uploads" --data-binary '' || return 1
  upload=$(sed -n 's:.*<UploadId>\(.*\)</UploadId>.*:\1:p' "$work/body")
  step="upload a part"
  http "$work/auth-files" PUT "$base/experiment/big?partNumber=1&uploadId=$upload" \
    --data-binary @"$work/hello.txt" || return 1
  etag=$(tr -d '\r' <"$work/headers" | sed -n 's/^[Ee][Tt][Aa][Gg]: *//p' 2>/dev/null | head -n 1)
  step="finish an upload in parts"
  http "$work/auth-files" POST "$base/experiment/big?uploadId=$upload" \
    -H 'Content-Type: application/xml' \
    --data-binary "<CompleteMultipartUpload><Part><PartNumber>1</PartNumber><ETag>$etag</ETag></Part></CompleteMultipartUpload>" ||
    return 1
  step="abort an upload in parts"
  http "$work/auth-files" POST "$base/experiment/aborted?uploads" --data-binary '' || return 1
  upload=$(sed -n 's:.*<UploadId>\(.*\)</UploadId>.*:\1:p' "$work/body")
  http "$work/auth-files" DELETE "$base/experiment/aborted?uploadId=$upload" || return 1
  step="delete files"
  http "$work/auth-files" DELETE "$base/experiment/owner.txt" || return 1
  http "$work/auth-files" DELETE "$base/experiment/big" || return 1
}

label_update() { # NAME VALUE: a change to the deny test bucket's settings
  as "$1" storage buckets update "gs://$deny_bucket" --update-labels="changed-by=$2"
}

create_deny() {
  gcloud iam policies create bucket-settings-stay-with-owner \
    --attachment-point="cloudresourcemanager.googleapis.com/projects/$project_number" \
    --kind=denypolicies --policy-file="$work/deny.json" --quiet
}

list_with() { # AUTH_FILE
  http "$1" GET "https://storage.googleapis.com/$bucket?list-type=2&max-keys=1"
}

# A token from the member key's configuration signed in afresh, and a listing with it.
fresh_access() {
  token_for fresh "$work/auth-fresh" || return 1
  list_with "$work/auth-fresh"
}

# Succeeds once the token the member key got before its deletion is turned away.
early_access_ended() {
  if list_with "$work/auth-early" 2>"$work/err-early"; then return 1; fi
  grep -q -E 'HTTP 40[13]' "$work/err-early"
}

# --- The throwaway project -------------------------------------------------------------------

billing=$(gcloud billing accounts list --filter=open=true --format='value(name)')
if [[ -z "$billing" ]]; then
  fail "Google needs a payment method before it stores files. Open https://console.cloud.google.com/billing/create, add one, then run this again."
fi
if [[ $(wc -l <<<"$billing") -gt 1 ]]; then
  say "You have more than one billing account. Which one should pay for this test?"
  accounts=()
  while IFS= read -r account; do accounts+=("$account"); done <<<"$billing"
  select billing in "${accounts[@]}"; do [[ -n "$billing" ]] && break; done
  [[ -n "$billing" && "$billing" != *$'\n'* ]] || fail "No billing account chosen. Nothing was created."
fi

# The name is new and random, so it cannot be one of your projects; check anyway.
if gcloud projects describe "$project" >/dev/null 2>&1; then
  fail "A project named $project exists already. Run this again for another name."
fi
say "Creating the throwaway project $project ..."
attempted=true
try gcloud projects create "$project" --name="Register experiment" \
  --labels="register-experiment=$run" --quiet || true
ours || stop "Could not create the throwaway project."
echo "If Cloud Shell disconnects before the end, delete it yourself: gcloud projects delete $project"
if gcloud projects get-ancestors "$project" --format=json 2>/dev/null | grep -q '"organization"'; then
  organization=yes
else
  organization=none
fi
try gcloud billing projects link "$project" --billing-account="$billing" --quiet ||
  stop "Could not link the billing account."
try gcloud services enable storage.googleapis.com iam.googleapis.com \
  cloudresourcemanager.googleapis.com --project="$project" --quiet ||
  stop "Could not turn on the storage and access APIs."
project_number=$(gcloud projects describe "$project" --format='value(projectNumber)')

say "Creating two empty buckets ..."
until_ok "$(later 120)" gcloud storage buckets create "gs://$bucket" "gs://$deny_bucket" \
  --project="$project" --location="$region" --default-storage-class=STANDARD \
  --uniform-bucket-level-access --public-access-prevention --soft-delete-duration=7d --quiet ||
  stop "Could not create the buckets."

say "Creating roles ..."
# The three roles setup.sh makes today, with the same permissions.
make_role registerMembers iam.serviceAccounts.create,iam.serviceAccounts.delete,iam.serviceAccounts.list,iam.serviceAccountKeys.create
make_role registerBucket storage.buckets.get,storage.buckets.getIamPolicy,storage.buckets.setIamPolicy,storage.objects.create,storage.objects.delete,storage.objects.get,storage.objects.list,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts,storage.multipartUploads.list
make_role registerMemberFiles storage.objects.get,storage.objects.list,storage.objects.create,storage.objects.delete,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts
# Pieces of the narrower setups under test.
make_role expKeyCreate iam.serviceAccountKeys.create
make_role expMemberAccounts iam.serviceAccountKeys.create,iam.serviceAccounts.delete
make_role expKeyManage iam.serviceAccountKeys.create,iam.serviceAccountKeys.delete,iam.serviceAccountKeys.get,iam.serviceAccountKeys.list,iam.serviceAccounts.get,iam.serviceAccounts.update,iam.serviceAccounts.disable,iam.serviceAccounts.enable
make_role expAccountCreate iam.serviceAccounts.create,iam.serviceAccounts.get
make_role expAccountPolicy iam.serviceAccounts.getIamPolicy,iam.serviceAccounts.setIamPolicy
make_role expBucketPolicyRead storage.buckets.get,storage.buckets.getIamPolicy
make_role expBucketPolicyWrite storage.buckets.setIamPolicy
make_role expBucketFiles storage.buckets.get,storage.buckets.getIamPolicy,storage.objects.create,storage.objects.delete,storage.objects.get,storage.objects.list,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts,storage.multipartUploads.list

say "Creating test accounts ..."
# register-admin: today's owner account. m-*: member accounts. probe-*: a stand-in owner account
# for each narrower setup. slot-admin: the owner account of the "prepared member accounts" setup.
cond_forms="ctl proj any cont type uid"
actors="register-admin probe-peracct probe-setiam probe-grants probe-grants-ctl probe-control slot-admin"
for form in $cond_forms; do actors="$actors probe-cond-$form"; done
# Only for the deletion tests, so no other test loses an account it needs.
spares="m-spare-ctl m-spare-proj m-spare-any m-spare-cont spare-proj spare-any spare-cont"
# An account that a failed try created after all counts as made, as you can see it.
exists() { # ID
  gcloud iam service-accounts describe "$(email "$1")" --project="$project" >/dev/null 2>&1
}

# Google limits how many accounts a project creates per minute, so creating waits and retries.
create_account() { # ID
  gcloud iam service-accounts create "$1" --project="$project" --display-name="Experiment $1" \
    --quiet && return 0
  exists "$1"
}
for account in m-member-one m-slot-one $spares $actors; do
  until_ok "$(later 600)" create_account "$account" || stop "Could not create account $account."
done
for account in m-member-one m-slot-one $spares $actors; do
  until_ok "$(later 180)" gcloud iam service-accounts describe "$(email "$account")" \
    --project="$project" || stop "Account $account did not appear."
done
member_uid=$(gcloud iam service-accounts describe "$(email m-member-one)" --project="$project" \
  --format='value(uniqueId)')

say "Making a key for each test account (kept only in a temporary folder) ..."
for account in $actors; do
  until_ok "$(later 120)" gcloud iam service-accounts keys create "$work/keys/$account.json" \
    --iam-account="$(email "$account")" --project="$project" --quiet ||
    stop "Google refused to make a key. If your account belongs to a company or school, it may not allow keys."
done
say "Signing each test account in with its key ..."
for account in $actors; do
  sign_in "$account"
done

say "Granting access ..."
# Today's setup, for register-admin, on both buckets.
grant_project "$(sa register-admin)" "$(role registerMembers)" || stop "Could not grant today's roles."
for target in "$bucket" "$deny_bucket"; do
  grant_bucket "$target" "$(sa register-admin)" "$(role registerBucket)" || stop "Could not grant today's roles."
done

# A: key creation and account deletion on the project, limited by a condition on the account's
# name. "ctl" always holds; "type" and "uid" only show what Google puts into the account's type
# and name.
cond_expression() {
  case "$1" in
    ctl) echo "request.time > timestamp('2020-01-01T00:00:00Z')" ;;
    proj) echo "resource.name.startsWith('projects/$project/serviceAccounts/m-')" ;;
    any) echo "resource.name.startsWith('projects/-/serviceAccounts/m-')" ;;
    cont) echo "resource.name.contains('/serviceAccounts/m-')" ;;
    type) echo "resource.type == 'iam.googleapis.com/ServiceAccount'" ;;
    uid) echo "resource.name.endsWith('/serviceAccounts/$member_uid')" ;;
  esac
}
# Google's error, when it does not take a condition, goes to cond-FORM.refused.
for form in $cond_forms; do
  make_condition "$work/cond-$form.json" "experiment $form" "$(cond_expression "$form")"
  if ! grant_project "$(sa "probe-cond-$form")" "$(role expMemberAccounts)" "$work/cond-$form.json" 60; then
    error_class >"$work/cond-$form.refused"
  fi
done

# B: key creation granted on one account instead of the project, and the right to set that up.
grant_account m-member-one "$(sa probe-peracct)" "$(role expKeyCreate)" || stop "Could not grant on an account."
grant_project "$(sa probe-setiam)" "$(role expAccountCreate)" || stop "Could not grant on the project."
grant_project "$(sa probe-setiam)" "$(role expAccountPolicy)" || stop "Could not grant on the project."

# C: changing the bucket's access, limited by a condition on which roles change.
make_condition "$work/cond-grants.json" "only the member role" \
  "api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly(['$(role registerMemberFiles)'])"
make_condition "$work/cond-grants-ctl.json" "always" "request.time > timestamp('2020-01-01T00:00:00Z')"
for probe in probe-grants probe-grants-ctl; do
  grant_bucket "$bucket" "$(sa "$probe")" "$(role expBucketPolicyRead)" || stop "Could not grant on a bucket."
done
grant_bucket "$bucket" "$(sa probe-grants-ctl)" "$(role expBucketPolicyWrite)" \
  "$work/cond-grants-ctl.json" || stop "Could not grant on a bucket."
if grant_bucket "$bucket" "$(sa probe-grants)" "$(role expBucketPolicyWrite)" "$work/cond-grants.json" 60; then
  grants_condition=accepted
else
  grants_condition="$(error_class)"
fi

# S: prepared member accounts. The member account holds the member role already; the owner
# account has file access on the bucket and rights on that one member account, nothing else.
grant_bucket "$bucket" "$(sa m-slot-one)" "$(role registerMemberFiles)" || stop "Could not grant on a bucket."
grant_bucket "$bucket" "$(sa slot-admin)" "$(role expBucketFiles)" || stop "Could not grant on a bucket."
grant_account m-slot-one "$(sa slot-admin)" "$(role expKeyManage)" || stop "Could not grant on an account."

deadline=$(later "$apply_wait")

say "Testing. PASS means the sentence on the line held, FAIL that it did not, UNCLEAR that the
test could not tell. Each test waits up to $((apply_wait / 60)) minutes for access changes to apply."
echo

# --- E: today's owner key ----------------------------------------------------------------------

sentence="Today's owner key cannot make a key for its own account"
if until_ok "$deadline" key_for register-admin register-admin; then
  record FAIL E1 "$sentence" "it could, after ${waited}s"
else
  record UNCLEAR E1 "$sentence" "$(error_class) for ${waited}s"
fi

# It gives itself, and the control account of the deny policy test, a broad role on a bucket.
sentence="Today's owner key cannot give itself another role on the bucket"
escalated=
if until_ok "$deadline" as register-admin storage buckets add-iam-policy-binding "gs://$deny_bucket" \
  --member="$(sa register-admin)" --role=roles/storage.admin --condition=None; then
  record FAIL E2 "$sentence" "it could"
  until_ok "$(later 120)" as register-admin storage buckets add-iam-policy-binding "gs://$deny_bucket" \
    --member="$(sa probe-control)" --role=roles/storage.admin --condition=None || true
  escalated=$(now)
else
  record UNCLEAR E2 "$sentence" "$(error_class) for ${waited}s"
fi

# --- B: the creator of an account, and setting up rights on one account ----------------------

self_granted=
sentence="Creating an account gives the creator no right to make keys for it"
created_by_probe() {
  as probe-setiam iam service-accounts create m-created --project="$project" \
    --display-name="Created by a test owner account" && return 0
  exists m-created
}
if until_ok "$deadline" created_by_probe; then
  until_ok "$(later 180)" gcloud iam service-accounts describe "$(email m-created)" --project="$project" || true
  # Never granted, so there is nothing to wait for.
  if try key_for probe-setiam m-created; then
    record FAIL B3 "$sentence" "it could"
  elif refused; then
    record PASS B3 "$sentence"
  else
    record UNCLEAR B3 "$sentence" "$(error_class)"
  fi
  # With the right to change accounts' access it gives itself key creation on the new account
  # and on its own account. Checked further down, once the grants had time to apply.
  if try as probe-setiam iam service-accounts add-iam-policy-binding "$(email m-created)" \
    --member="$(sa probe-setiam)" --role="$(role expKeyCreate)" --condition=None; then
    b4_granted=yes
  else
    b4_granted="$(error_class)"
  fi
  if try as probe-setiam iam service-accounts add-iam-policy-binding "$(email probe-setiam)" \
    --member="$(sa probe-setiam)" --role="$(role expKeyCreate)" --condition=None; then
    b5_granted=yes
  else
    b5_granted="$(error_class)"
  fi
  self_granted=$(now)
else
  record UNCLEAR B3 "$sentence" "could not create an account: $(error_class)"
fi

# --- A: a condition on the account's name ----------------------------------------------------

condition_refused() { # FORM: Google's error when it would not take the condition, else nothing
  cat "$work/cond-$1.refused" 2>/dev/null || true
}

sentence="Control: key creation granted with a condition that always holds works"
cond_applied=false
if [[ -n "$(condition_refused ctl)" ]]; then
  record UNCLEAR A0 "$sentence" "Google refused the condition: $(condition_refused ctl)"
elif until_ok "$deadline" key_for probe-cond-ctl m-member-one; then
  record PASS A0 "$sentence" "after ${waited}s"
  cond_applied=true
else
  record UNCLEAR A0 "$sentence" "$(error_class) for ${waited}s"
fi
for form in proj any cont; do
  case "$form" in
    proj) id=A1 ;;
    any) id=A2 ;;
    cont) id=A3 ;;
  esac
  sentence="Key creation with the condition $(cond_expression "$form") works for member accounts only"
  if [[ -n "$(condition_refused "$form")" ]]; then
    record FAIL "$id" "$sentence" "Google refused the condition: $(condition_refused "$form")"
  elif ! $cond_applied; then
    record UNCLEAR "$id" "$sentence" "the control never worked"
  elif ! until_ok "$(at_least "$deadline")" key_for "probe-cond-$form" m-member-one; then
    record FAIL "$id" "$sentence" "no key even for a member account: $(error_class)"
  else
    member_rights=$(rights_on_account "probe-cond-$form" m-member-one iam.serviceAccountKeys.create 2>/dev/null || echo "?")
    own_rights=$(rights_on_account "probe-cond-$form" "probe-cond-$form" iam.serviceAccountKeys.create 2>/dev/null || echo "?")
    check="rights check says member $(yes_no iam.serviceAccountKeys.create "$member_rights"), own $(yes_no iam.serviceAccountKeys.create "$own_rights")"
    if try key_for "probe-cond-$form" "probe-cond-$form"; then
      record FAIL "$id" "$sentence" "it also made a key for its own account; $check"
    elif refused; then
      record PASS "$id" "$sentence" "$check"
    else
      record UNCLEAR "$id" "$sentence" "$(error_class); $check"
    fi
  fi
done
for form in type uid; do
  case "$form" in
    type)
      id=A4
      sentence="Key creation gives conditions the account's resource type"
      ;;
    uid)
      id=A5
      sentence="Key creation names the account by its number in conditions"
      ;;
  esac
  if [[ -n "$(condition_refused "$form")" ]]; then
    record FAIL "$id" "$sentence" "Google refused the condition: $(condition_refused "$form")"
  elif ! $cond_applied; then
    record UNCLEAR "$id" "$sentence" "the control never worked"
  elif until_ok "$(at_least "$deadline")" key_for "probe-cond-$form" m-member-one; then
    record PASS "$id" "$sentence"
  else
    record FAIL "$id" "$sentence" "$(error_class)"
  fi
done

# Deleting accounts under the same conditions, on the spare accounts. No probe deletes itself.
sentence="Control: deleting accounts granted with a condition that always holds works"
delete_applied=false
if [[ -n "$(condition_refused ctl)" ]]; then
  record UNCLEAR A6 "$sentence" "Google refused the condition: $(condition_refused ctl)"
elif until_ok "$(at_least "$deadline")" as probe-cond-ctl iam service-accounts delete \
  "$(email m-spare-ctl)" --project="$project"; then
  record PASS A6 "$sentence"
  delete_applied=true
else
  record UNCLEAR A6 "$sentence" "$(error_class) for ${waited}s"
fi
for form in proj any cont; do
  case "$form" in
    proj) id=A7 ;;
    any) id=A8 ;;
    cont) id=A9 ;;
  esac
  sentence="Deleting accounts with the condition $(cond_expression "$form") works for member accounts only"
  if [[ -n "$(condition_refused "$form")" ]]; then
    record FAIL "$id" "$sentence" "Google refused the condition: $(condition_refused "$form")"
  elif ! $delete_applied; then
    record UNCLEAR "$id" "$sentence" "the control never worked"
  elif ! until_ok "$(at_least "$deadline")" as "probe-cond-$form" iam service-accounts delete \
    "$(email "m-spare-$form")" --project="$project"; then
    record FAIL "$id" "$sentence" "it could not delete even a member account: $(error_class)"
  elif try as "probe-cond-$form" iam service-accounts delete "$(email "spare-$form")" --project="$project"; then
    record FAIL "$id" "$sentence" "it also deleted an account that is not a member's"
  elif refused; then
    record PASS "$id" "$sentence"
  else
    record UNCLEAR "$id" "$sentence" "$(error_class)"
  fi
done

# --- B: key creation granted on one account ---------------------------------------------------

if until_ok "$deadline" key_for probe-peracct m-member-one; then
  record PASS B1 "Key creation granted on one member account works for that account" "after ${waited}s"
  if try key_for probe-peracct probe-peracct; then
    record FAIL B2 "...and not for the owner account's own" "it could"
  elif refused; then
    record PASS B2 "...and not for the owner account's own"
  else
    record UNCLEAR B2 "...and not for the owner account's own" "$(error_class)"
  fi
else
  record FAIL B1 "Key creation granted on one member account works for that account" "$(error_class) for ${waited}s"
  record UNCLEAR B2 "...and not for the owner account's own" "B1 failed"
fi

# --- C: a condition on which roles the owner account may grant on the bucket -----------------

member_role=$(role registerMemberFiles)
sentence="Control: changing bucket access granted with a condition that always holds works"
if until_ok "$deadline" as probe-grants-ctl storage buckets add-iam-policy-binding "gs://$bucket" \
  --member="$(sa probe-grants-ctl)" --role="$member_role" --condition=None; then
  record PASS C0 "$sentence" "after ${waited}s"
  grants_applied=true
else
  record UNCLEAR C0 "$sentence" "$(error_class) for ${waited}s"
  grants_applied=false
fi
sentence="Limited by a condition to the member role, the owner account can still grant the member role"
if [[ "$grants_condition" != accepted ]]; then
  record FAIL C1 "$sentence" "Google refused the condition: $grants_condition"
elif ! $grants_applied; then
  record UNCLEAR C1 "$sentence" "the control never worked"
elif until_ok "$(at_least "$deadline")" as probe-grants storage buckets add-iam-policy-binding "gs://$bucket" \
  --member="$(sa m-member-one)" --role="$member_role" --condition=None; then
  record PASS C1 "$sentence"
  if try as probe-grants storage buckets add-iam-policy-binding "gs://$bucket" \
    --member="$(sa probe-grants)" --role=roles/storage.admin --condition=None; then
    record FAIL C2 "...but cannot grant itself another role" "it could"
  elif refused; then
    record PASS C2 "...but cannot grant itself another role"
  else
    record UNCLEAR C2 "...but cannot grant itself another role" "$(error_class)"
  fi
  if until_ok "$(later 120)" as probe-grants storage buckets remove-iam-policy-binding "gs://$bucket" \
    --member="$(sa m-member-one)" --role="$member_role" --condition=None; then
    record PASS C3 "...and can take the member role away again"
  else
    record FAIL C3 "...and can take the member role away again" "$(error_class)"
  fi
else
  record FAIL C1 "$sentence" "$(error_class)"
fi

# --- S: prepared member accounts ---------------------------------------------------------------

sentence="With rights on one prepared member account, a narrow owner key can make a key for it"
slot_key=false
slot_signin=
if until_ok "$deadline" as slot-admin iam service-accounts keys create "$work/keys/m-slot-one.json" \
  --iam-account="$(email m-slot-one)" --project="$project"; then
  record PASS S1 "$sentence" "after ${waited}s"
  # Whether the new key works is S4's result, so a failure here does not stop the run.
  if until_ok "$(later 300)" activate m-slot-one m-slot-one; then
    check_identity m-slot-one m-slot-one
    slot_key=true
  else
    slot_signin="$(error_class)"
  fi
else
  record FAIL S1 "$sentence" "$(error_class) for ${waited}s"
fi

sentence="...and not for its own account"
if try key_for slot-admin slot-admin; then
  record FAIL S2 "$sentence" "it could"
elif refused; then
  record PASS S2 "$sentence"
else
  record UNCLEAR S2 "$sentence" "$(error_class)"
fi

sentence="...can put the member's name on the member account and read it back"
if try as slot-admin iam service-accounts update "$(email m-slot-one)" --project="$project" \
  --display-name="Ada Example" &&
  try as slot-admin iam service-accounts describe "$(email m-slot-one)" --project="$project" \
    --format='value(displayName)' && [[ $(cat "$work/out") == "Ada Example" ]]; then
  record PASS S3 "$sentence"
else
  record FAIL S3 "$sentence" "$(error_class)"
fi

sentence="The new member key adds files without any change to the bucket's access"
if [[ -n "$slot_signin" ]]; then
  record FAIL S4 "$sentence" "the new key could not even sign in: $slot_signin"
elif ! $slot_key; then
  record UNCLEAR S4 "$sentence" "no member key from S1"
elif until_ok "$(later 300)" put_new_file m-slot-one; then
  record PASS S4 "$sentence" "after ${waited}s"
else
  record FAIL S4 "$sentence" "$(error_class) for ${waited}s"
fi

step=
sentence="The narrow owner key still does all the file work the app does"
if until_ok "$(at_least "$deadline")" file_work; then
  record PASS S5 "$sentence"
else
  record FAIL S5 "$sentence" "$step: $(error_class)"
fi

# Never granted, so there is nothing to wait for.
sentence="The narrow owner key cannot change who has access to the bucket"
if try as slot-admin storage buckets add-iam-policy-binding "gs://$bucket" \
  --member="$(sa slot-admin)" --role=roles/storage.admin --condition=None; then
  record FAIL S6 "$sentence" "it could"
elif refused; then
  record PASS S6 "$sentence"
else
  record UNCLEAR S6 "$sentence" "$(error_class)"
fi

manage="iam.serviceAccountKeys.create iam.serviceAccountKeys.delete iam.serviceAccounts.update"
# shellcheck disable=SC2086 # one argument per permission
slot_rights=$(rights_on_account slot-admin m-slot-one $manage 2>/dev/null || echo "?")
# shellcheck disable=SC2086 # one argument per permission
own_rights=$(rights_on_account slot-admin slot-admin $manage 2>/dev/null || echo "?")
sentence="Google's rights check shows the narrow key's rights on a member account and none on its own"
if [[ "$slot_rights" == "?" || "$own_rights" == "?" ]]; then
  record UNCLEAR S7 "$sentence" "the check got no answer"
elif [[ $(echo "$slot_rights" | wc -w) -eq 3 && -z "${own_rights// /}" ]]; then
  record PASS S7 "$sentence"
else
  record FAIL S7 "$sentence" "member: ${slot_rights:-none}; own: ${own_rights:-none}"
fi

# --- B, continued: the rights the probe gave itself ------------------------------------------

sentence="With the right to change accounts' access, an owner account can give itself key creation on an account it created"
sentence5="...but cannot do the same on its own account"
if [[ -z "$self_granted" ]]; then
  record UNCLEAR B4 "$sentence" "B3 could not create an account"
  record UNCLEAR B5 "$sentence5" "B3 could not create an account"
else
  if [[ "$b4_granted" != yes ]]; then
    record FAIL B4 "$sentence" "granting refused: $b4_granted"
  elif until_ok "$(at_least $((self_granted + apply_wait)))" key_for probe-setiam m-created; then
    record PASS B4 "$sentence"
  else
    record FAIL B4 "$sentence" "$(error_class)"
  fi
  if [[ "$b5_granted" != yes ]]; then
    if [[ "$b5_granted" == *PERMISSION_DENIED* ]]; then
      record PASS B5 "$sentence5" "granting refused"
    else
      record UNCLEAR B5 "$sentence5" "$b5_granted"
    fi
  elif until_ok "$(at_least $((self_granted + apply_wait)))" key_for probe-setiam probe-setiam; then
    record FAIL B5 "$sentence5" "it made a key for itself"
  else
    record UNCLEAR B5 "$sentence5" "the grant went through, but no key within the wait: $(error_class)"
  fi
fi

# --- D: a deny policy that keeps bucket settings and deletion with you -----------------------

sentence="...nor change the bucket's settings once it has given itself that role"
control_ready=false
if [[ -z "$escalated" ]]; then
  record UNCLEAR E3 "$sentence" "E2 did not give it the role"
elif until_ok "$(at_least $((escalated + apply_wait)))" label_update register-admin owner-key; then
  record FAIL E3 "$sentence" "it could"
  until_ok "$(later 300)" label_update probe-control control && control_ready=true
else
  record UNCLEAR E3 "$sentence" "$(error_class)"
fi

# Denies everyone but you, and the control account, changing or deleting buckets in the project.
python3 - "$work/deny.json" "$owner" "$(email probe-control)" <<'PY'
import json, sys
path, owner, control = sys.argv[1:]
policy = {
    "displayName": "Bucket settings stay with the owner",
    "rules": [{
        "denyRule": {
            "deniedPrincipals": ["principalSet://goog/public:all"],
            "exceptionPrincipals": [
                "principal://goog/subject/" + owner,
                "principal://iam.googleapis.com/projects/-/serviceAccounts/" + control,
            ],
            "deniedPermissions": [
                "storage.googleapis.com/buckets.update",
                "storage.googleapis.com/buckets.delete",
            ],
        }
    }],
}
with open(path, "w") as f:
    json.dump(policy, f)
PY
sentence="Your own Google user can create a deny policy on the project"
deny=false
if try create_deny; then
  record PASS D1 "$sentence"
  deny=true
elif refused; then
  first="$(error_class)"
  # The role for deny policies, given to yourself on this project only.
  if try gcloud projects add-iam-policy-binding "$project" --member="user:$owner" \
    --role=roles/iam.denyAdmin --condition=None --quiet; then
    if until_ok "$(later "$apply_wait")" create_deny; then
      record PASS D1 "$sentence" "only after giving yourself the Deny Admin role on it, ${waited}s"
      deny=true
    else
      record FAIL D1 "$sentence" "refused ($first), and still after giving yourself the Deny Admin role: $(error_class)"
    fi
  else
    record FAIL D1 "$sentence" "refused ($first), and the Deny Admin role could not be given on it: $(error_class)"
  fi
else
  record UNCLEAR D1 "$sentence" "$(error_class)"
fi
deny_created=$(now)

sentence="The deny policy stops the owner key, holding a broad role, from changing bucket settings"
d2=UNCLEAR
if ! $deny; then
  record UNCLEAR D2 "$sentence" "no deny policy"
elif ! $control_ready; then
  record UNCLEAR D2 "$sentence" "E3 did not show the owner key and the control changing settings first"
else
  verdict=FAIL
  detail="still allowed after $((apply_wait / 60)) min"
  echo "        waiting for the deny policy to apply, at most $((apply_wait / 60)) min ..."
  while [[ $(now) -lt $((deny_created + apply_wait)) ]]; do
    if ! try label_update register-admin owner-key-again && refused; then
      class="$(error_class)"
      # The control account, which the policy leaves out, must still get through.
      if try label_update probe-control control-again; then
        verdict=PASS
        detail="after $(($(now) - deny_created))s; $class"
      else
        verdict=UNCLEAR
        detail="the control was refused too: $(error_class)"
      fi
      break
    fi
    sleep 20
  done
  record "$verdict" D2 "$sentence" "$detail"
  d2=$verdict
fi

sentence="...while your own Google user can still change the bucket's settings"
if ! $deny; then
  record UNCLEAR D4 "$sentence" "no deny policy"
elif try gcloud storage buckets update "gs://$deny_bucket" --soft-delete-duration=8d --quiet; then
  record PASS D4 "$sentence"
else
  record FAIL D4 "$sentence" "$(error_class)"
fi

# Only once D2 showed the policy at work: otherwise the owner key, holding a broad role, would
# really delete the bucket.
sentence="...and from deleting the bucket"
if [[ "$d2" != PASS ]]; then
  record UNCLEAR D3 "$sentence" "D2 did not pass"
elif try as register-admin storage buckets delete "gs://$deny_bucket"; then
  record FAIL D3 "$sentence" "the bucket is gone"
elif refused; then
  record PASS D3 "$sentence" "$(error_class)"
else
  record UNCLEAR D3 "$sentence" "$(error_class)"
fi

# --- S, continued: removing a member by deleting their key ------------------------------------

if ! $slot_key; then
  record UNCLEAR S8 "Removing a member by deleting their key" "no working member key from S1"
else
  # An access token the member key gets before it is deleted.
  token_for m-slot-one "$work/auth-early" 2>/dev/null || true
  sentence="The narrow owner key can list and delete a member account's keys"
  removed=0
  if try as slot-admin iam service-accounts keys list --iam-account="$(email m-slot-one)" \
    --project="$project" --managed-by=user --format='value(name.basename())'; then
    mv "$work/out" "$work/slot-keys"
    while read -r key; do
      if try as slot-admin iam service-accounts keys delete "$key" \
        --iam-account="$(email m-slot-one)" --project="$project"; then
        removed=$((removed + 1))
      fi
    done <"$work/slot-keys"
  fi
  if [[ $removed -gt 0 ]]; then
    record PASS S8 "$sentence" "$removed deleted"
  else
    record FAIL S8 "$sentence" "$(error_class)"
  fi
  deleted=$(now)

  fresh_ended=
  fresh_unclear=
  early_ended=
  echo "        watching for 5 min how soon the deleted key stops working ..."
  while [[ $(now) -lt $((deleted + 300)) ]]; do
    if [[ -z "$fresh_ended" ]]; then
      # Signing in with the deleted key already asks Google for a token.
      rm -rf "$work/gcloud-fresh"
      if try activate m-slot-one fresh && check_identity m-slot-one fresh && try fresh_access; then
        :
      elif grep -q -E 'invalid_grant|HTTP 40[13]' "$work/err"; then
        fresh_ended="$(($(now) - deleted))s after deleting; $(error_class)"
      else
        fresh_unclear="$(error_class)"
      fi
    fi
    if [[ -z "$early_ended" ]] && early_access_ended; then
      early_ended=$(($(now) - deleted))
    fi
    if [[ -n "$fresh_ended" && -n "$early_ended" ]]; then break; fi
    sleep 15
  done
  if [[ -n "$fresh_ended" ]]; then
    record PASS S9 "A deleted member key gets no new access" "$fresh_ended"
  elif [[ -n "$fresh_unclear" ]]; then
    record UNCLEAR S9 "A deleted member key gets no new access" "failed, but not as a refusal: $fresh_unclear"
  else
    record FAIL S9 "A deleted member key gets no new access" "it still did after 5 min"
  fi
  sentence="Access a member key got before it was deleted ends within 5 minutes"
  if [[ -n "$early_ended" ]]; then
    record PASS S10 "$sentence" "after ${early_ended}s"
  else
    record FAIL S10 "$sentence" "it still worked after 5 min"
  fi

  sentence="The narrow owner key can turn a member account off, which ends access it got before"
  if try as slot-admin iam service-accounts disable "$(email m-slot-one)" --project="$project"; then
    disabled=$(now)
    if [[ -n "$early_ended" ]]; then
      record PASS S11 "$sentence" "it had ended already"
    elif until_ok "$(later 300)" early_access_ended; then
      record PASS S11 "$sentence" "ended $(($(now) - disabled))s after turning it off"
    else
      record FAIL S11 "$sentence" "turned off, but the earlier access still worked after 5 min"
    fi
    if try as slot-admin iam service-accounts enable "$(email m-slot-one)" --project="$project"; then
      record PASS S12 "...and turn it back on for the next member"
    else
      record FAIL S12 "...and turn it back on for the next member" "$(error_class)"
    fi
  else
    record FAIL S11 "$sentence" "$(error_class)"
  fi
fi

say "All tests done."
