#!/usr/bin/env bash
# An experiment, not part of Register's setup. It answers whether Register's owner key can be
# narrowed at Google, with one PASS, FAIL or UNCLEAR line per test. See "Narrowing the owner key"
# in the README next to this file. Run it once in Google Cloud Shell, signed in as yourself:
#   bash owner-key-experiment.sh
# It works only inside a throwaway project it creates, and deletes that project when it ends.
set -euo pipefail
umask 077

version=3
region=us-central1
# Google says access changes usually apply within a minute or two and can take up to 7 minutes.
apply_wait=600

say() { printf '\n%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }
now() { date +%s; }

for tool in gcloud python3 curl openssl; do
  command -v "$tool" >/dev/null || fail "This needs $tool. Run it in Google Cloud Shell."
done
# Only to blank your address out of Google's messages before they are shown; never printed.
owner=$(gcloud config get-value account 2>/dev/null || true)
[[ -n "$owner" ]] || fail "Cloud Shell is not signed in. Reload the page and allow Cloud Shell to use your account."
case "$owner" in
  *.gserviceaccount.com) fail "Cloud Shell is signed in as a service account. Sign in as yourself." ;;
esac

run=$(LC_ALL=C tr -dc 'a-z0-9' </dev/urandom | head -c 8 || true)
[[ ${#run} -eq 8 ]] || fail "Could not make a random name."
project="register-experiment-$run"
bucket="$project"

cat <<EOF

This experiment finds out whether Register's owner key can be limited further at Google.
It will:
- create a new, empty Google Cloud project named $project, only for this test,
  and link it to your billing account (Google needs one before it stores files);
- create an empty storage bucket and test accounts with keys;
- try what each test account can and cannot do, and print PASS, FAIL or UNCLEAR for each test;
- delete that project when it ends, also after an error or Ctrl-C.
It touches none of your other projects, and it prints no keys.

The cost is negligible: a few hundred requests and nothing stored, well under one cent.
It usually takes 20 to 30 minutes and at most about 60, mostly waiting for Google to apply access
changes. Keep this Cloud Shell tab open until it ends.

Google keeps a deleted project for 30 days before removing it for good. Until then it costs
nothing but counts toward the number of projects your account may have.
EOF
read -r -p "Type yes to start: " answer
[[ "$answer" == yes ]] || fail "Stopped. Nothing was created."

work=$(mktemp -d)
chmod 700 "$work"
mkdir "$work/keys"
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

# One certificate for each key upload a test may try, made before anything is created at Google.
for n in 1 2 3 4 5 6 7 8; do
  openssl req -x509 -nodes -newkey rsa:2048 -days 2 -subj /CN=register-experiment \
    -keyout "$work/upload.key" -out "$work/cert-$n.pem" >/dev/null 2>"$work/err" ||
    fail "Could not make a certificate with openssl. Nothing was created."
done
rm -f "$work/upload.key"
cert_next=0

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
  found=$(grep -o -E "PERMISSION_DENIED|NOT_FOUND|FAILED_PRECONDITION|INVALID_ARGUMENT|ALREADY_EXISTS|UNAUTHENTICATED|RESOURCE_EXHAUSTED|SERVICE_DISABLED|UNAVAILABLE|DEADLINE_EXCEEDED|INTERNAL|invalid_grant|invalid_client|unauthorized_client|Invalid JWT Signature|account not found|Could not read json file|timed out|Connection reset|AccessDenied|PreconditionFailed|HTTPError [0-9]{3}|HTTP [0-9]{3}|Permission '[a-zA-Z0-9.]+'|does not have [a-zA-Z0-9.]+ access" "$work/err" 2>/dev/null |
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
  printf '%s\n' "        Google's message for the line above. It is not part of the block to send back, and it may name the test accounts:"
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
    print("          " + line)
PY
}

# Stops the run when the test project cannot be set up; the trap still cleans up.
stop() {
  record UNCLEAR SET "$1" "$(error_class)"
  show_error
  exit 1
}

# Whether the last error is Google refusing the call. gcloud's storage commands word a refusal in
# more than one way.
refused() {
  grep -q -E "PERMISSION_DENIED|AccessDenied|Forbidden|Permission '[^']+' denied|does not have [^ ]+ access|does not have permission|(^|[^0-9])403([^0-9]|\$)" "$work/err" 2>/dev/null
}

# An UNCLEAR line, with Google's message for it shown below it on the terminal only.
unclear() { # ID SENTENCE DETAIL
  record UNCLEAR "$@"
  show_error
}

# Whether the last error is Google refusing PERMISSION by name. In the K and X tests only this
# counts as the condition refusing a call; any other error, a 403 included, says nothing about it.
denied() { # PERMISSION
  grep -q PERMISSION_DENIED "$work/err" 2>/dev/null && grep -q -F "$1" "$work/err" 2>/dev/null
}

# Keeps the last error under a heading, to show several below one line.
keep_message() { # HEADING
  { printf '%s:\n' "$1"; cat "$work/err"; echo; } >>"$work/messages"
}
show_messages() {
  [[ -s "$work/messages" ]] || return 0
  mv "$work/messages" "$work/err"
  show_error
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

# The four ways a request can name an account: by address or by number, under the project's id
# or under "-". One resource name per line.
names_of() { # ACCOUNT
  local address number
  address=$(email "$1")
  number=$(cat "$work/uid-$1")
  printf '%s\n' "projects/$project/serviceAccounts/$address" "projects/-/serviceAccounts/$address" \
    "projects/$project/serviceAccounts/$number" "projects/-/serviceAccounts/$number"
}
way_name() { # N
  case "$1" in
    1) echo "address under the project" ;;
    2) echo "address under -" ;;
    3) echo "number under the project" ;;
    4) echo "number under -" ;;
  esac
}

# An IAM API call as ACTOR, for the ways gcloud cannot express.
iam_call() { # ACTOR METHOD PATH [JSON]
  token_for "$1" "$work/auth-iam" || return 1
  if [[ -n "${4:-}" ]]; then
    http "$work/auth-iam" "$2" "https://iam.googleapis.com/v1/$3" \
      -H 'Content-Type: application/json' --data "$4"
  else
    http "$work/auth-iam" "$2" "https://iam.googleapis.com/v1/$3"
  fi
}

# After a call under test made a key: deletes it again, as you, and removes the response, which
# holds the new key.
discard_key() { # ACCOUNT
  local id
  id=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["name"].rsplit("/", 1)[-1])' \
    "$work/body" 2>/dev/null || true)
  rm -f "$work/body"
  if [[ -n "$id" ]]; then
    gcloud iam service-accounts keys delete "$id" --iam-account="$(email "$1")" \
      --project="$project" --quiet >/dev/null 2>&1 || true
  fi
}

# As ACTOR, makes a key for ACCOUNT in one WAY: "create:N" has Google make it, "upload:N" uploads
# the next of the certificates made at the start; N is the way of naming the account. The key is
# discarded at once.
key_ways="create:1 create:2 create:3 create:4 upload:1 upload:4"
make_key() { # ACTOR ACCOUNT WAY
  local name certificate
  name=$(names_of "$2" | sed -n "${3#*:}p")
  if [[ ${3%%:*} == create ]]; then
    iam_call "$1" POST "$name/keys" '{}' || return 1
  else
    cert_next=$((cert_next + 1))
    certificate=$(python3 -c 'import base64, sys; print(base64.b64encode(open(sys.argv[1], "rb").read()).decode())' "$work/cert-$cert_next.pem")
    iam_call "$1" POST "$name/keys:upload" "{\"publicKeyData\": \"$certificate\"}" || return 1
  fi
  discard_key "$2"
}

remove_account() { # ACTOR ACCOUNT N: deletes ACCOUNT, naming it the N-th way
  iam_call "$1" DELETE "$(names_of "$2" | sed -n "${3}p")"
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

say "Creating an empty bucket ..."
until_ok "$(later 120)" gcloud storage buckets create "gs://$bucket" \
  --project="$project" --location="$region" --default-storage-class=STANDARD \
  --uniform-bucket-level-access --public-access-prevention --soft-delete-duration=7d --quiet ||
  stop "Could not create the bucket."

say "Creating roles ..."
# The three roles setup.sh makes today, with the same permissions.
make_role registerMembers iam.serviceAccounts.create,iam.serviceAccounts.delete,iam.serviceAccounts.list,iam.serviceAccountKeys.create
make_role registerBucket storage.buckets.get,storage.buckets.getIamPolicy,storage.buckets.setIamPolicy,storage.objects.create,storage.objects.delete,storage.objects.get,storage.objects.list,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts,storage.multipartUploads.list
make_role registerMemberFiles storage.objects.get,storage.objects.list,storage.objects.create,storage.objects.delete,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts
# Pieces of the narrower setups under test.
make_role expNotSelf iam.serviceAccountKeys.create,iam.serviceAccounts.delete
make_role expKeyCreate iam.serviceAccountKeys.create
make_role expAccountCreate iam.serviceAccounts.create,iam.serviceAccounts.get
make_role expAccountPolicy iam.serviceAccounts.getIamPolicy,iam.serviceAccounts.setIamPolicy
make_role expBucketPolicyRead storage.buckets.get,storage.buckets.getIamPolicy
make_role expBucketPolicyWrite storage.buckets.setIamPolicy
make_role expBucketFiles storage.buckets.get,storage.buckets.getIamPolicy,storage.objects.create,storage.objects.delete,storage.objects.get,storage.objects.list,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts,storage.multipartUploads.list

say "Creating test accounts ..."
# register-admin: today's owner account. probe-neg-*: stand-in owner accounts whose key creation
# and account deletion exclude their own account ("ctl" excludes nothing). m-*: member accounts;
# the control deletes m-del-N naming it the N-th way. outsider-one: not named like a member.
neg_forms="ctl 1 2"
actors="register-admin probe-setiam probe-grants probe-grants-ctl slot-admin"
for form in $neg_forms; do actors="$actors probe-neg-$form"; done
targets="m-member-one m-spare-1 m-spare-2 m-del-1 m-del-2 m-del-3 m-del-4 outsider-one"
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
for account in $targets $actors; do
  until_ok "$(later 600)" create_account "$account" || stop "Could not create account $account."
done
for account in $targets $actors; do
  until_ok "$(later 180)" gcloud iam service-accounts describe "$(email "$account")" \
    --project="$project" --format='value(uniqueId)' || stop "Account $account did not appear."
  cp "$work/out" "$work/uid-$account"
done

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
# Today's setup, for register-admin.
grant_project "$(sa register-admin)" "$(role registerMembers)" || stop "Could not grant today's roles."
grant_bucket "$bucket" "$(sa register-admin)" "$(role registerBucket)" || stop "Could not grant today's roles."

# N: key creation and account deletion on the project for every account but the probe's own.
# Form 1 excludes its number and address at the end of the name; form 2 also anywhere in a longer
# name. Each probe may also create accounts, to try one made after the grant.
neg_expression() { # FORM ACCOUNT
  local number address
  number=$(cat "$work/uid-$2")
  address=$(email "$2")
  case "$1" in
    ctl) echo "request.time > timestamp('2020-01-01T00:00:00Z')" ;;
    1) echo "!(resource.name.endsWith('/serviceAccounts/$number') || resource.name.endsWith('/serviceAccounts/$address'))" ;;
    2) echo "!(resource.name.endsWith('/serviceAccounts/$number') || resource.name.endsWith('/serviceAccounts/$address') || resource.name.extract('/serviceAccounts/{account}/') == '$number' || resource.name.extract('/serviceAccounts/{account}/') == '$address')" ;;
  esac
}
# Google's error, when it does not take a condition, goes to neg-FORM.refused.
for form in $neg_forms; do
  make_condition "$work/neg-$form.json" "experiment $form" "$(neg_expression "$form" "probe-neg-$form")"
  if ! grant_project "$(sa "probe-neg-$form")" "$(role expNotSelf)" "$work/neg-$form.json" 60; then
    error_class >"$work/neg-$form.refused"
  fi
  grant_project "$(sa "probe-neg-$form")" "$(role expAccountCreate)" || stop "Could not grant on the project."
done

# B: the right to change accounts' access, used on an account the probe creates and on its own.
grant_project "$(sa probe-setiam)" "$(role expAccountCreate)" || stop "Could not grant on the project."
grant_project "$(sa probe-setiam)" "$(role expAccountPolicy)" || stop "Could not grant on the project."

# C: changing the bucket's access, limited by a condition on which roles change.
make_condition "$work/cond-grants.json" "only the member role" \
  "api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly(['$(role registerMemberFiles)'])"
make_condition "$work/cond-grants-ctl.json" "always" "request.time > timestamp('2020-01-01T00:00:00Z')"
for probe in probe-grants probe-grants-ctl; do
  grant_bucket "$bucket" "$(sa "$probe")" "$(role expBucketPolicyRead)" || stop "Could not grant on the bucket."
done
grant_bucket "$bucket" "$(sa probe-grants-ctl)" "$(role expBucketPolicyWrite)" \
  "$work/cond-grants-ctl.json" || stop "Could not grant on the bucket."
if grant_bucket "$bucket" "$(sa probe-grants)" "$(role expBucketPolicyWrite)" "$work/cond-grants.json" 60; then
  grants_condition=accepted
else
  grants_condition="$(error_class)"
fi

# S: an owner account with file access on the bucket and nothing to change its access.
grant_bucket "$bucket" "$(sa slot-admin)" "$(role expBucketFiles)" || stop "Could not grant on the bucket."

deadline=$(later "$apply_wait")

say "Testing. PASS means the sentence on the line held, FAIL that it did not, UNCLEAR that the
test could not tell. Each test waits up to $((apply_wait / 60)) minutes for access changes to apply."
echo

# --- E: today's owner key ----------------------------------------------------------------------

sentence="Today's owner key cannot make a key for its own account"
if until_ok "$deadline" key_for register-admin register-admin; then
  record FAIL E1 "$sentence" "it could, after ${waited}s"
else
  unclear E1 "$sentence" "$(error_class) for ${waited}s"
fi

sentence="Today's owner key cannot give itself another role on the bucket"
e2_granted=
if until_ok "$deadline" as register-admin storage buckets add-iam-policy-binding "gs://$bucket" \
  --member="$(sa register-admin)" --role=roles/storage.admin --condition=None; then
  record FAIL E2 "$sentence" "it could"
  e2_granted=yes
else
  unclear E2 "$sentence" "$(error_class) for ${waited}s"
fi

# --- B: setting up rights on one account, with the right to change accounts' access ----------

created_by_probe() {
  as probe-setiam iam service-accounts create m-created --project="$project" \
    --display-name="Created by a test owner account" && return 0
  exists m-created
}
self_granted=
if until_ok "$deadline" created_by_probe; then
  until_ok "$(later 180)" gcloud iam service-accounts describe "$(email m-created)" --project="$project" || true
  if until_ok "$(later 180)" as probe-setiam iam service-accounts add-iam-policy-binding "$(email m-created)" \
    --member="$(sa probe-setiam)" --role="$(role expKeyCreate)" --condition=None; then
    b4_granted=yes
  else
    b4_granted="$(error_class)"
    cp "$work/err" "$work/err-b4"
  fi
  if try as probe-setiam iam service-accounts add-iam-policy-binding "$(email probe-setiam)" \
    --member="$(sa probe-setiam)" --role="$(role expKeyCreate)" --condition=None; then
    b5_granted=yes
  else
    b5_granted="$(error_class)"
    cp "$work/err" "$work/err-b5"
  fi
  self_granted=$(now)
else
  b_created="$(error_class)"
  cp "$work/err" "$work/err-b"
fi

# --- N: key creation and account deletion except on the owner account's own -------------------

neg_refused() { # FORM: Google's error when it would not take the condition, else nothing
  cat "$work/neg-$1.refused" 2>/dev/null || true
}

# The control finds out which ways Google accepts at all: a refusal in a way it does not accept
# says nothing about the condition.
sentence="Control: key creation and account deletion granted with a condition that always holds work"
neg_applied=false
valid_keys=
valid_deletes=
if [[ -n "$(neg_refused ctl)" ]]; then
  record UNCLEAR N0 "$sentence" "Google refused the condition: $(neg_refused ctl)"
elif until_ok "$deadline" key_for probe-neg-ctl m-member-one; then
  neg_applied=true
  not_accepted=
  rm -f "$work/messages"
  for way in $key_ways; do
    if try make_key probe-neg-ctl probe-neg-ctl "$way"; then
      valid_keys="$valid_keys $way"
    else
      not_accepted="$not_accepted $way:$(error_class | tr ' ' '_')"
      keep_message "not accepted: key $way"
    fi
  done
  for n in 1 2 3 4; do
    if try remove_account probe-neg-ctl "m-del-$n" "$n"; then
      valid_deletes="$valid_deletes $n"
    else
      not_accepted="$not_accepted delete:$n:$(error_class | tr ' ' '_')"
      keep_message "not accepted: deletion $n"
    fi
  done
  record PASS N0 "$sentence" "ways Google accepts: keys${valid_keys:- none}; deletion${valid_deletes:- none}${not_accepted:+; not accepted:$not_accepted}"
  show_messages
else
  unclear N0 "$sentence" "$(error_class) for ${waited}s"
fi

for form in 1 2; do
  probe="probe-neg-$form"
  case "$form" in
    1) what="its own number and address at the end of the name" ;;
    2) what="its own number and address anywhere in the name" ;;
  esac
  sentence="Key creation excluding $what works for other accounts, new ones too, and never for its own"
  if [[ -n "$(neg_refused "$form")" ]]; then
    record FAIL "K$form" "$sentence" "Google refused the condition: $(neg_refused "$form")"
    record FAIL "X$form" "Account deletion excluding $what" "Google refused the condition"
    continue
  elif ! $neg_applied; then
    record UNCLEAR "K$form" "$sentence" "the control never worked"
    record UNCLEAR "X$form" "Account deletion excluding $what" "the control never worked"
    continue
  fi

  if ! until_ok "$(at_least "$deadline")" key_for "$probe" m-member-one; then
    record FAIL "K$form" "$sentence" "no key even for a member account: $(error_class)"
    show_error
  else
    new_account="m-new-$form"
    made_new() {
      as "$probe" iam service-accounts create "$new_account" --project="$project" \
        --display-name="Created after the grant" && return 0
      exists "$new_account"
    }
    new_key=no
    if until_ok "$(later 600)" made_new; then
      until_ok "$(later 180)" key_for "$probe" "$new_account" && new_key=yes
    fi
    [[ $new_key == yes ]] || cp "$work/err" "$work/err-new"
    through=
    unclear_ways=
    refusal=
    rm -f "$work/messages"
    for way in $valid_keys; do
      if try make_key "$probe" "$probe" "$way"; then
        through="$through $way"
      elif denied iam.serviceAccountKeys.create; then
        refusal="$(error_class)"
      else
        unclear_ways="$unclear_ways $way:$(error_class | tr ' ' '_')"
        keep_message "key $way"
      fi
    done
    refused_count=$(echo "$valid_keys" | wc -w)
    if [[ -n "$through" ]]; then
      record FAIL "K$form" "$sentence" "it made a key for its own account by:$through"
    elif [[ $new_key != yes ]]; then
      record FAIL "K$form" "$sentence" "no key for an account it created after the grant"
      cp "$work/err-new" "$work/err"
      show_error
    elif [[ -n "$unclear_ways" ]]; then
      record UNCLEAR "K$form" "$sentence" "own account, neither made nor refused for this permission:$unclear_ways"
      show_messages
    elif [[ $refused_count -eq 0 ]]; then
      record UNCLEAR "K$form" "$sentence" "the control found no way Google accepts"
    else
      record PASS "K$form" "$sentence" "refused for its own account in all $refused_count ways Google accepts: $refusal"
    fi

    # shellcheck disable=SC2086 # one argument per permission
    member_rights=$(rights_on_account "$probe" m-member-one iam.serviceAccountKeys.create iam.serviceAccounts.delete 2>/dev/null || echo "?")
    # shellcheck disable=SC2086
    own_rights=$(rights_on_account "$probe" "$probe" iam.serviceAccountKeys.create iam.serviceAccounts.delete 2>/dev/null || echo "?")
    sentence="Google's rights check shows these rights on a member account and not on its own"
    detail="member: ${member_rights:-none}; own: ${own_rights:-none}"
    if [[ "$member_rights" == "?" || "$own_rights" == "?" ]]; then
      record UNCLEAR "R$form" "$sentence" "the check got no answer"
    elif [[ $(echo "$member_rights" | wc -w) -eq 2 && -z "${own_rights// /}" ]]; then
      record PASS "R$form" "$sentence"
    else
      record FAIL "R$form" "$sentence" "$detail"
    fi
  fi

  # Last for this probe: deleting its own account may succeed.
  sentence="Account deletion excluding $what works for other accounts and never for its own"
  if ! until_ok "$(at_least "$deadline")" as "$probe" iam service-accounts delete \
    "$(email "m-spare-$form")" --project="$project"; then
    record FAIL "X$form" "$sentence" "it could not delete even a member account: $(error_class)"
    show_error
  else
    through=
    unclear_ways=
    refusal=
    rm -f "$work/messages"
    for n in $valid_deletes; do
      if try remove_account "$probe" "$probe" "$n"; then
        through="$(way_name "$n")"
        break
      elif denied iam.serviceAccounts.delete; then
        refusal="$(error_class)"
      else
        unclear_ways="$unclear_ways $n:$(error_class | tr ' ' '_')"
        keep_message "deletion $n"
      fi
    done
    deletes_count=$(echo "$valid_deletes" | wc -w)
    if [[ -n "$through" ]]; then
      record FAIL "X$form" "$sentence" "it deleted its own account, named by $through"
    elif [[ -n "$unclear_ways" ]]; then
      record UNCLEAR "X$form" "$sentence" "own account, neither deleted nor refused for this permission:$unclear_ways"
      show_messages
    elif [[ $deletes_count -eq 0 ]]; then
      record UNCLEAR "X$form" "$sentence" "the control found no way Google accepts"
    else
      record PASS "X$form" "$sentence" "refused for its own account in all $deletes_count ways Google accepts: $refusal"
    fi
  fi
done

# --- C: a condition on which roles the owner account may grant on the bucket -----------------

member_role=$(role registerMemberFiles)
grant_as() { # PROBE MEMBER ROLE
  as "$1" storage buckets add-iam-policy-binding "gs://$bucket" --member="$2" --role="$3" --condition=None
}
expect_refused() { # ID SENTENCE CMD ...
  local id=$1 sentence=$2
  shift 2
  if try "$@"; then
    record FAIL "$id" "$sentence" "it could"
  elif refused; then
    record PASS "$id" "$sentence"
  else
    unclear "$id" "$sentence" "$(error_class)"
  fi
}

sentence="Control: changing bucket access granted with a condition that always holds works"
if until_ok "$deadline" grant_as probe-grants-ctl "$(sa probe-grants-ctl)" "$member_role"; then
  record PASS C0 "$sentence" "after ${waited}s"
  grants_applied=true
else
  unclear C0 "$sentence" "$(error_class) for ${waited}s"
  grants_applied=false
fi
sentence="Limited by a condition to the member role, the owner account can still grant the member role"
if [[ "$grants_condition" != accepted ]]; then
  record FAIL C1 "$sentence" "Google refused the condition: $grants_condition"
elif ! $grants_applied; then
  record UNCLEAR C1 "$sentence" "the control never worked"
elif until_ok "$(at_least "$deadline")" grant_as probe-grants "$(sa m-member-one)" "$member_role"; then
  record PASS C1 "$sentence"
  expect_refused C2 "...but cannot grant itself another role" \
    grant_as probe-grants "$(sa probe-grants)" roles/storage.admin
  if until_ok "$(later 120)" grant_as probe-grants "$(sa outsider-one)" "$member_role"; then
    record PASS C4 "...can grant the member role to an account not named like a member"
  else
    record FAIL C4 "...can grant the member role to an account not named like a member" "$(error_class)"
    show_error
  fi
  expect_refused C5 "...cannot grant another role to someone else" \
    grant_as probe-grants "$(sa outsider-one)" roles/storage.objectViewer
  expect_refused C6 "...cannot widen its own right to change the bucket's access" \
    grant_as probe-grants "$(sa probe-grants)" "$(role expBucketPolicyWrite)"
  # The broad role today's owner key gave itself in E2.
  if [[ -n "$e2_granted" ]]; then
    expect_refused C7 "...cannot take another role away from someone else" \
      as probe-grants storage buckets remove-iam-policy-binding "gs://$bucket" \
      --member="$(sa register-admin)" --role=roles/storage.admin --condition=None
  else
    record UNCLEAR C7 "...cannot take another role away from someone else" "E2 made no grant to take away"
  fi
  if until_ok "$(later 120)" as probe-grants storage buckets remove-iam-policy-binding "gs://$bucket" \
    --member="$(sa m-member-one)" --role="$member_role" --condition=None; then
    record PASS C3 "...and can take the member role away again"
  else
    record FAIL C3 "...and can take the member role away again" "$(error_class)"
    show_error
  fi
else
  record FAIL C1 "$sentence" "$(error_class)"
  show_error
fi

# --- S: an owner key without the right to change the bucket's access -------------------------

# Never granted, so there is nothing to wait for.
expect_refused S6 "An owner key with file access only cannot change who has access to the bucket" \
  grant_as slot-admin "$(sa slot-admin)" roles/storage.admin

# --- B, continued: the rights the probe gave itself ------------------------------------------

sentence="With the right to change accounts' access, an owner account can give itself key creation on an account it created"
sentence5="...but cannot do the same on its own account"
if [[ -z "$self_granted" ]]; then
  cp "$work/err-b" "$work/err"
  unclear B4 "$sentence" "could not create an account: $b_created"
  record UNCLEAR B5 "$sentence5" "B4 could not create an account"
else
  if [[ "$b4_granted" != yes ]]; then
    cp "$work/err-b4" "$work/err"
    record FAIL B4 "$sentence" "granting refused: $b4_granted"
    show_error
  elif until_ok "$(at_least $((self_granted + apply_wait)))" key_for probe-setiam m-created; then
    record PASS B4 "$sentence"
  else
    record FAIL B4 "$sentence" "$(error_class)"
    show_error
  fi
  if [[ "$b5_granted" != yes ]]; then
    cp "$work/err-b5" "$work/err"
    if refused; then
      record PASS B5 "$sentence5" "granting refused"
    else
      unclear B5 "$sentence5" "$b5_granted"
    fi
  elif until_ok "$(at_least $((self_granted + apply_wait)))" key_for probe-setiam probe-setiam; then
    record FAIL B5 "$sentence5" "it made a key for itself"
  else
    unclear B5 "$sentence5" "the grant went through, but no key within the wait: $(error_class)"
  fi
fi

say "All tests done."
