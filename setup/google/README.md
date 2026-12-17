# Google Cloud setup

`setup.sh` turns a Google account into a Register bucket. The owner never runs it from this
folder: the app shows a one-line command (`provision::google::setup_command`) that carries this
script, and opens their Cloud Shell terminal to paste it into. See "Google Cloud" in
`docs/architecture.md` for why, and for the exact permissions it grants.

## What the owner does

1. Click "Open Google Cloud" in the app and sign in. First-time users accept Google Cloud's terms.
2. Paste the command, press Enter, and pick where files are stored.
3. If the account has no payment method, the script says so and links to the page to add one;
   add it and paste the command again. (New accounts may get Google's free trial credit.)
4. Copy the setup code the script prints into the app, then close Cloud Shell.

## Replacing the owner key

After the owner key leaked or was lost, the app's "Replace owner access" shows the same kind of
command with `--replace-owner-key <bucket>` added. To open a register on a computer that does not
have it, `register open-as-owner --steps` shows the command with `--replace-owner-key` alone: the
script then finds the projects of the signed-in account that hold `register-admin`, shows each
with its register's name, asks which one when there are several, and deletes nothing until the
owner types `yes`. Storage that holds no register yet is named as such and not offered. In the
project of that bucket the script deletes every user-managed key of `register-admin`, enables the account if it was disabled,
creates one new key and prints a setup code for the app. It does not touch the bucket, its
settings or the member accounts, and says what it changed. Run again, it deletes the key the
previous run made, so only the last code works. The steps around it are under "Replace the owner
key" in `docs/threat-model.md`.

`crates/register-core/tests/setup_scripts/google.rs` runs this mode against a stand-in for `gcloud`;
what Google does with the commands is in the checklist below.

## What it costs

Billed by Google to the owner's billing account (list prices for `us-central1`, December 2026):

- storage about $0.020 per GB per month, including deleted files for the 7 days Google keeps
  them (see "Erased files" below);
- downloads about $0.12 per GB;
- about $0.005 per 1,000 uploads or listings and $0.0004 per 1,000 reads;
- nothing for the record of who changed files (see "Who changed what" below): Google keeps it
  30 days at no charge, and a register's few thousand entries a month stay far inside the
  50 GiB of logs a month that every project gets free.

Before free allowances, 50 GB stored for a month plus 50 GB of downloads costs about $7,
plus requests. Google's [monthly free allowance](https://cloud.google.com/storage/pricing)
is shared across `us-central1`, `us-east1` and `us-west1`. It includes 5 GB-months of standard
storage, 5,000 Class A and 50,000 Class B operations, and 100 GB of qualifying transfers from
North America per destination. Transfers to Australia and China are excluded.
Cloud Shell itself is free.

## Erased files

Every member's app erases a project for good once its time in the trash has run out (30 days
unless the owner changes it in the app), and the owner can erase one sooner. Google keeps deleted
files for the bucket's soft-delete window (7 days, the least Google allows) before they are gone,
so an erased project's files are billed for one more week: about $0.005 per GB erased. A longer
window gives the owner longer to notice and undo a mistaken erase or a misused member key, and
costs only for deleted files: 30 days would make it about $0.02 per GB erased. To change it:
`gcloud storage buckets update gs://BUCKET --soft-delete-duration=30d`.

Deleted files can be brought back within the window: the bucket's page in the console shows them
under "Show deleted data", and in Cloud Shell `gcloud storage ls --soft-deleted` lists them and
`gcloud storage restore` brings them back. To undo an erase, follow the
[recovery steps](../../docs/threat-model.md#undo-a-wrong-erase-or-a-deletion). Have everyone
quit Register, wait for restoration to finish before removing the erased record, then put the
project back from the trash immediately. Otherwise the next automatic pass can erase it again.

## Who changed what

The script turns on Cloud Storage's data-write audit log for the project, so every file
created or deleted in the bucket is recorded with the service account that did it: the owner's
app is `register-admin@<project>.iam.gserviceaccount.com`, each member `m-<member id>@…`, whose
display name is the member's name (`gcloud iam service-accounts list --project=<project>`).
Without it Google records changes to access and settings, but not who deleted or replaced a
file. Deletions of the last 30 days:

```bash
gcloud logging read --project=<project> --freshness=30d \
  'protoPayload.serviceName="storage.googleapis.com" AND protoPayload.methodName="storage.objects.delete"' \
  --format='table(timestamp, protoPayload.authenticationInfo.principalEmail, protoPayload.resourceName)'
```

`storage.objects.create` lists additions the same way. To turn the log on for a bucket made
before the script did it, see "Recovery" in `docs/threat-model.md`.

## Testing against a real bucket

The `Google Cloud` workflow (`.github/workflows/google-cloud.yml`, started by hand) runs
`crates/register-core/tests/google_cloud.rs`. It needs three repository secrets:

| Secret | Value |
| --- | --- |
| `REGISTER_TEST_GCS_BUCKET` | the bucket name `setup.sh` created, e.g. `register-k3x9q2mz` |
| `REGISTER_TEST_GCS_OWNER_KEY` | the admin key file (JSON) of that bucket |
| `REGISTER_TEST_GCS_MEMBER_KEY` | a member key file (JSON) for the same bucket |

To make them, run the script in your own Cloud Shell and keep the key instead of the code:

```bash
bash setup.sh us-central1                     # note the project and bucket it prints
project=register-...; bucket=register-...
gcloud iam service-accounts keys create owner.json \
  --iam-account="register-admin@$project.iam.gserviceaccount.com"
gcloud iam service-accounts create m-ci-member --project="$project" --display-name="CI member"
gcloud storage buckets add-iam-policy-binding "gs://$bucket" \
  --role="projects/$project/roles/registerMemberFiles" \
  --member="serviceAccount:m-ci-member@$project.iam.gserviceaccount.com"
gcloud iam service-accounts keys create member.json \
  --iam-account="m-ci-member@$project.iam.gserviceaccount.com"
```

Paste each file's content into its secret, then delete both files. The test writes under a fresh
random prefix each run and leaves its objects behind, apart from the ones it checks a member can
delete; it also creates and deletes one member service account.

## Manual checklist

Run once with a fresh personal Google account, then with an account that has no billing:

- [ ] The app's command runs in Cloud Shell without asking for further sign-in.
- [ ] Without billing the script stops with the link and creates nothing.
- [ ] The bucket shows uniform access, public access prevention "enforced", soft delete 7 days
      and the multipart lifecycle rule in the console.
- [ ] Pasting the printed code into the app creates the register; pasting it again says the
      storage already holds a register.
- [ ] An invite created by the app joins on another computer within a few minutes.
- [ ] The member can publish a version and upload a file above 32 MB.
- [ ] Publishing on top of a version that already exists reports a conflict, not an access error.
- [ ] A project in the trash disappears from every member's list once its time there has run out,
      with only a member's app running, and nothing is left under its `blobs/<project id>/`.
- [ ] Revoking the member stops their access within about ten minutes and removes them from the
      member list.
- [ ] In the console, the admin service account holds no role outside the project.
- [ ] With the owner key, creating a key for `register-admin` itself, uploading one and deleting
      the account are refused in every way of naming the account (address or number, under
      `projects/PROJECT/` and `projects/-/`; `gcloud iam service-accounts keys create`,
      `gcloud iam service-accounts keys upload` and `gcloud iam service-accounts delete` in a
      configuration signed in with that key, or the IAM REST API), while inviting and removing a
      member in the app work.
- [ ] With the owner key, granting or removing any role but `registerMemberFiles` on the bucket
      is refused (`gcloud storage buckets add-iam-policy-binding … --role=roles/storage.admin`).
- [ ] After a member publishes, `gcloud logging read` (see "Who changed what") lists the
      member's service account creating the version record.
- [ ] With a company Google Workspace account the script explains that keys are not allowed.
- [ ] After `gcloud iam service-accounts disable` on `register-admin`, the owner's app reports
      that the storage refused its owner access and leads to "Replace owner access".
- [ ] The replacement command, pasted into Cloud Shell, lists and deletes the old keys, enables
      the account, and its code is accepted by the app within a minute; the app then shows the
      projects and the members. Note whether it warns that member management could not be
      confirmed, once with no member and once with one, and check that the new access can
      invite, list and remove a temporary member either way.
- [ ] The replacement command without a bucket, in an account with two registers, one
      unrelated `register-…` project and one storage set up without a register, lists only the
      two registers with their names, names the storage as holding no register yet, deletes
      no key when the answer to its question is not `yes`, and the code it prints for the
      chosen one opens that register with `register open-as-owner` on a
      computer that does not have it; the first computer then reports that the storage refused
      its owner access.
- [ ] A member's key put into a setup code (`setup.sh --setup-code BUCKET KEY_FILE`) is refused
      by `register open-as-owner FOLDER --check` because it cannot read the bucket's settings.
- [ ] Running the replacement command twice leaves one key
      (`gcloud iam service-accounts keys list --iam-account=register-admin@… --managed-by=user`),
      and the first code is refused.
- [ ] After deleting the owner's keychain entry, the app lists the register as needing new owner
      access and the replacement brings it back.
- [ ] An erased project's files come back with the recovery steps in `docs/threat-model.md`
      ("Undo a wrong erase or a deletion"), including the `gcloud storage restore` wildcards.
