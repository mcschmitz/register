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

- storage about $0.020 per GB per month, including deleted files for the 7 days they are kept;
- downloads about $0.12 per GB;
- about $0.005 per 1,000 uploads and $0.0004 per 1,000 reads or listings.

A 50 GB register that members download 50 GB from each month costs about $7 a month. Google's
free allowance (5 GB of storage and 100 GB of downloads a month) applies only in `us-central1`,
`us-east1` and `us-west1`, so the North America choice is cheapest for small registers.
Cloud Shell itself is free.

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
for role in roles/storage.objectViewer roles/storage.objectCreator; do
  gcloud storage buckets add-iam-policy-binding "gs://$bucket" --role="$role" \
    --member="serviceAccount:m-ci-member@$project.iam.gserviceaccount.com"
done
gcloud iam service-accounts keys create member.json \
  --iam-account="m-ci-member@$project.iam.gserviceaccount.com"
```

Paste each file's content into its secret, then delete both files. The test writes under a fresh
random prefix each run and leaves its objects behind; it also creates and deletes one member
service account.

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
- [ ] Revoking the member stops their access within about ten minutes and removes them from the
      member list.
- [ ] In the console, the admin service account cannot delete the bucket, and holds no role
      outside the project.
- [ ] With a company Google Workspace account the script explains that keys are not allowed.
