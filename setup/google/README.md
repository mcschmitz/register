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

## What it costs

Billed by Google to the owner's billing account (list prices for `us-central1`, December 2026):

- storage about $0.020 per GB per month, including deleted files for the 7 days Google keeps
  them (see "Erased files" below);
- downloads about $0.12 per GB;
- about $0.005 per 1,000 uploads and $0.0004 per 1,000 reads or listings.

A 50 GB register that members download 50 GB from each month costs about $7 a month. Google's
free allowance (5 GB of storage and 100 GB of downloads a month) applies only in `us-central1`,
`us-east1` and `us-west1`, so the North America choice is cheapest for small registers.
Cloud Shell itself is free.

## Erased files

Every member's app erases a project for good once it has been in the trash for 30 days, and the
owner can erase one sooner or prune old versions. Erased files first move to `erasing/` in the
bucket for a week, in case a member's app still needs them, and are then deleted; Google keeps
deleted files for the bucket's soft-delete window (7 days, the least Google allows) before they are
gone. So erased files are billed for about three weeks after erasing: about $0.014 per GB erased.
A longer window gives the owner longer to notice and undo a mistaken erase or a misused member key,
and costs only for deleted files: 30 days would make it about $0.045 per GB erased. To change it:
`gcloud storage buckets update gs://BUCKET --soft-delete-duration=30d`.

Deleted files can be brought back within the window: the bucket's page in the console shows them
under "Show deleted data", and in Cloud Shell `gcloud storage ls --soft-deleted` lists them and
`gcloud storage restore` brings them back. To undo an erase within a week, bring back the
project's version records (`projects/<project id>/v/`): the apps then put its files back from
`erasing/` by themselves.

## Buckets set up before members could erase

The setup script now creates a role `registerMemberFiles` that the app grants to each member.
Buckets set up before have no such role, and inviting a member there fails until the owner runs
this once in Cloud Shell (with the project the setup printed):

```bash
project=register-...
gcloud iam roles create registerMemberFiles --project="$project" --stage=GA \
  --title="Register: a member's access to files" \
  --permissions=storage.objects.get,storage.objects.list,storage.objects.create,storage.objects.delete,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts
```

Members invited before keep their read-and-add access: their apps only put back erased files a
version still needs, and the other apps erase.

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
      with only the member's app running, and its files show up under `erasing/` for a week.
- [ ] Revoking the member stops their access within about ten minutes and removes them from the
      member list.
- [ ] In the console, the admin service account cannot delete the bucket, and holds no role
      outside the project.
- [ ] With a company Google Workspace account the script explains that keys are not allowed.
