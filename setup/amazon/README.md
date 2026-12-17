# Amazon Web Services setup

`setup.sh` turns an Amazon Web Services account into Register storage. The owner never runs it
from this folder: Register shows a one-line command (`provision::amazon::setup_command`) that
carries this script, to paste into AWS CloudShell. See "Amazon S3" in `docs/architecture.md`
for what it makes and the exact permissions.

## What the owner does

1. Open AWS CloudShell (`https://console.aws.amazon.com/cloudshell/home`) and sign in, as the
   account's root user or as an administrator.
2. Paste the command, press Enter, and pick where files are stored.
3. Copy the setup code the script prints into Register, then close CloudShell.

In the app this is **Create a register** with Amazon Web Services chosen. On the command line,
`register setup-storage amazon` shows the command; `register create` then reads the code.

The account must be on the paid plan. Amazon closes an account on its free plan after six
months, or sooner once its credits are used up, and later deletes everything in it; the script
stops on such an account and says so. Upgrading costs nothing by itself. An account older than
Amazon's two plans has no plan record and is fine.

For Northern Virginia, setup first checks that the account doesn't already own storage with
the chosen name. It stops if it cannot list the account's storage. If setup is interrupted,
it tries to remove only what Amazon confirmed this run created.

## Owner access for more computers, and replacing it

Every computer the owner works on has its own owner access: an IAM user in the register's owners
group with one key. The script makes them:

- `--add-device [BUCKET]` makes owner access for one more computer and prints a setup code for
  it. The owner's other computers keep theirs.
- `--replace-owner-access [BUCKET]` ends owner access on every computer (deletes their keys and
  users) and makes one new, after a computer was lost or a code may have leaked. Without a
  bucket, it lists the account's registers and asks which one, then asks to confirm. Storage
  that holds no register yet is named as such and not offered.

Each mode also takes `--name NAME`, the name the owner's other computers show for the one it
makes. The app fills it in, encoded so that nothing of the name reaches the shell; the script
refuses anything else.

Neither changes the files, the bucket's settings or the members. Owner access cannot make more
owner access, so a leaked code never outlives a replacement.

Ending one computer needs no terminal: `register devices` lists the computers with owner
access, with their names and when they were added, and `register end-device ID` ends one,
another computer or this one, within a minute.

`crates/register-core/tests/setup_scripts/amazon.rs` runs every mode against a stand-in for
`aws`; what Amazon does with the commands is in the checklist below.

## What it costs

Billed by Amazon to the owner's account, at Amazon's list prices for S3 Standard in
`us-east-1` and `eu-west-1` in December 2026 (see
[Amazon's price list](https://aws.amazon.com/s3/pricing/)):

- storage about $0.023 per GB per month, including deleted and replaced files for the 7 days
  they are kept;
- downloads to the internet free for the first 100 GB a month across the account, then about
  $0.09 per GB;
- about $0.005 per 1,000 uploads or listings and $0.0004 per 1,000 reads. A member whose app is
  open all day lists the storage about 2,900 times a day, about $0.43 a month; less while the
  app is in the background;
- nothing for the users, groups and policies, and nothing for CloudShell.

The other places the setup offers cost a little more: storage about $0.0245 per GB per month in
Frankfurt (`eu-central-1`) and $0.025 in Tokyo (`ap-northeast-1`) and Sydney (`ap-southeast-2`),
and downloads beyond the free 100 GB about $0.114 per GB from Tokyo and Sydney. Requests cost
about the same everywhere.

Storing 50 GB and downloading 50 GB in a month comes to about $1.20, plus requests; about $1.25
in Frankfurt, Tokyo or Sydney.

## Deleted and replaced files

The bucket keeps every version: a file that is deleted or replaced stays as an older version for
7 days (`DAYS_KEPT` at the top of the script), then Amazon removes it. No Register key can delete
or read older versions, or change that rule; only the account itself can.

To bring files back, sign in to CloudShell and remove the delete markers under the files' path.
For an erased project, first have everyone quit Register, including you. In the S3 console
open your register's bucket (`BUCKET`). Under `projects/ID/v/` an erased project has one
remaining record. Check its project name and `"erased":true`, and note the project's `ID`
and the record's full path. Substitute the bucket name and project ID below.

```bash
for prefix in "projects/ID/" "blobs/ID/"; do
  aws s3api list-object-versions --bucket BUCKET --prefix "$prefix" \
    --query 'DeleteMarkers[?IsLatest].[Key,VersionId]' --output text |
  while read -r key version; do
    aws s3api delete-object --bucket BUCKET --key "$key" --version-id "$version"
  done
done
```

Check that both the version records and file contents are back. If anything is missing or
failed, leave the erased record in place. Once both are complete, delete only the erased
record with `aws s3api delete-object --bucket BUCKET --key projects/ID/v/000000NN.json`,
using the exact path you noted. Restart Register on your computer and choose **Put back** in
the trash immediately, before the next automatic erase. Once the project is back in the list,
everyone else can restart Register.

A file that was replaced comes back by copying its older
version over it (`aws s3api copy-object` with `--copy-source BUCKET/KEY?versionId=VERSION`); the
console's "Show versions" switch shows them too.

## Who changed what

Amazon keeps no record here of which key created or deleted a file: the setup makes no audit
trail, to keep it free and simple. After a wrong deletion the files can be brought back, but not
the name of the member whose key did it. Changes to users, keys, groups and the bucket's
settings are in CloudTrail's event history for 90 days at no charge (CloudTrail, Event history,
in the console).

## Testing against a real bucket

The [cloud tests](../../docs/cloud-tests.md) use the setup code for a dedicated test bucket
in `REGISTER_TEST_AMAZON_SETUP`. Each run creates and removes its own member and checks the
owner computer list.

## Manual checklist

Run once with an account on the paid plan, then with one on the free plan:

- [ ] The app's command runs in CloudShell signed in as root, and as an administrator user.
- [ ] On the free plan the script stops with its explanation and creates nothing.
- [ ] The bucket shows versioning on, all four public access blocks, "Bucket owner enforced",
      the lifecycle rule and the bucket policy with its three refusals in the console.
- [ ] Pasting the printed code into the app creates the register; pasting it again says the
      storage already holds a register.
- [ ] An invite created by the app joins on another computer within a minute.
- [ ] The member can publish a version and upload a file above 32 MB.
- [ ] Publishing on top of a version that already exists reports a conflict, not an access error.
- [ ] A project in the trash disappears from every member's list once its time there has run out,
      with only a member's app running, and nothing current is left under its `blobs/<project id>/`.
- [ ] Within a minute of revoking the member, a new command with their key is refused.
      Check that they are gone from the member list and the account's IAM users. An open
      connection can still read files for longer.
- [ ] `--add-device` gives a second computer owner access while the first keeps it.
- [ ] `register devices` on either computer lists both, with the name given in `--name`, and
      marks the computer it runs on.
- [ ] `register end-device` from the first ends the second within a minute; ending itself from
      the second (after adding it again) stops it too, and the first then no longer lists it.
- [ ] `--replace-owner-access` ends the first two and its code is accepted within a minute; the
      app then shows the projects and the members, and member management is confirmed.
- [ ] An erased project's files come back with the commands above and the recovery steps.
