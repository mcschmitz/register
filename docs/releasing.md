# Releasing

## Is signing needed?

No. Signing is optional, and everything below works without it.

- A copy built on the computer that runs it (`pnpm --filter @register/desktop tauri build`)
  opens without any warning: macOS and Windows only warn about apps downloaded from the
  internet.
- An unsigned `.dmg` attached to a GitHub release works. The first time it is opened, the person
  confirms it once with *Open Anyway* (see "What people see without signing"); on Windows it is
  *More info → Run anyway*.
- The releases of a private repository can only be downloaded by people who have access to that
  repository, signed in to GitHub. Members of a register who are not collaborators need the
  files from somewhere else, for example one of the public places under "Where to publish them".

Signing only takes those one-time warnings away for people who download the app.

## Version

The app has one version number: `version` under `[workspace.package]` in the root `Cargo.toml`.
The window, the installers and the update check all read it from there.

Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html), `major.minor.patch`:

- **Patch** (0.1.0 → 0.1.1): fixes only. Everyone can keep working together whatever patch they
  have.
- **Minor** (0.1.1 → 0.2.0): something new that copies of the previous version still work next
  to.
- **Major** (1.4.0 → 2.0.0): a breaking change. For Register that means a new version writes
  something to a register or to a register's folder that the previous version cannot read
  (`FORMAT_VERSION` goes up), so everyone in a register has to update together, or a feature
  people rely on is removed.
- Before 1.0.0 the minor number takes the place of the major: a breaking change raises it
  (0.1.3 → 0.2.0), and anything else may be a patch.

[CHANGELOG.md](../CHANGELOG.md) lists what each version changed, in the
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format. A pull request that changes
something people will notice adds a line under `Unreleased`.

To release:

1. In a pull request into `development`: change the version in `Cargo.toml` (and let
   `cargo check` update `Cargo.lock`); in `CHANGELOG.md` rename `Unreleased` to the version with
   today's date, start a new empty `Unreleased` above it and update the links at the bottom.
   Promote it to `main`.
2. Tag the release commit on `main` `v<version>` and push the tag:
   `git tag v0.2.0 && git push origin v0.2.0`.
3. The **Desktop app** workflow refuses a tag that does not match the version, builds the macOS
   disk image and the Windows installer, and creates a draft release with them. Publishing the
   draft is done by hand.
4. If updates are set up, they reach the app only once the update files are in the public place
   (below). With a releases repository the workflow has already created a draft release there;
   publish it by hand. Otherwise upload the files by hand.

Starting **Desktop app** by hand, for any branch or tag, builds the same files, signed as far as
the secrets allow, and keeps them as the run's artifacts for 14 days, without a release. With a
releases repository set up, ticking the rehearsal option also creates a draft release there (see
"Publishing to a releases repository").

| System | File | Notes |
| --- | --- | --- |
| macOS 10.13 or later, Apple silicon and Intel | `Register_<version>_universal.dmg` | One app for both kinds of Mac. |
| Windows 10 and 11, 64-bit | `Register_<version>_x64-setup.exe` | Installs for the current user; no administrator rights. |

Files built without a signing certificate have `_unsigned` before the extension.

### Windows: WebView2

Register's window uses Microsoft's WebView2, which is part of Windows 11 and of every supported
Windows 10. The installer only checks for it and, if it is missing, downloads Microsoft's small
WebView2 installer and runs it silently. Run without administrator rights, that installer puts
WebView2 in the user's profile, so the whole installation still needs none. Bundling WebView2
instead would add about 127 MB to every download for machines that almost never exist, and
Register needs the internet anyway.

## What people see without signing

This is the state until the certificates below exist.

- **macOS**: the app carries only an ad hoc signature. Opening it the first time shows
  "“Register” Not Opened. Apple could not verify “Register” is free of malware…" with *Done* and
  *Move to Trash*. The person opens *System Settings → Privacy & Security*, scrolls down, clicks
  *Open Anyway* next to the message about Register and confirms with their Mac password. After
  that it opens normally, until the next version replaces it.
- **Windows**: the browser may say the file "isn't commonly downloaded". Starting the installer
  shows "Windows protected your PC" (SmartScreen) with "Unknown publisher"; the person clicks
  *More info*, then *Run anyway*. Windows 11 with Smart App Control turned on blocks unsigned apps
  outright, and only turning Smart App Control off gets around it. Each new version starts over.

## Signing for macOS

What the owner obtains:

1. **Apple Developer Program** membership, 99 USD a year (or the local price), as an individual,
   with the Apple Account that will hold the certificate. The free account cannot notarize.
2. A **Developer ID Application** certificate (not "Apple Development" or "Apple
   Distribution"), created by the account holder under *Certificates, Identifiers & Profiles*.
   On a Mac: *Keychain Access → Certificate Assistant → Request a Certificate From a Certificate
   Authority*, saved to disk; upload it, download the `.cer`, open it, then in Keychain Access
   export the certificate with its private key as a `.p12` with a password. Without a Mac the
   request and the `.p12` can be made with `openssl`.
3. A **notarization credential**: an App Store Connect API key. In App Store Connect, *Users and
   Access → Integrations → Team Keys*, add a key with the *Developer* role. Note the Issuer ID and
   the Key ID and download the `.p8` file (possible only once).

Repository secrets (*Settings → Secrets and variables → Actions → Secrets*):

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | the `.p12` as one line of base64: `openssl base64 -A -in certificate.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12`'s password |
| `APPLE_API_ISSUER` | the Issuer ID |
| `APPLE_API_KEY` | the Key ID |
| `APPLE_API_KEY_P8` | the whole content of the `.p8` file |

With all five the workflow signs the app, has Apple notarize it and the disk image, and staples
the result, so the app opens without any warning, also offline. With some but not all, the build
stops and names what is missing.

## Signing for Windows

Since 2023 a code signing certificate's key has to live in hardware or in the issuer's cloud
service, so a certificate file in a secret is no longer an option. Since 2024 no kind of
certificate removes the SmartScreen warning at once: reputation builds up with downloads of files
signed by the same publisher, and it carries over to later versions, which unsigned files never
do. The realistic options today:

| Option | Rough cost | Who can get it | SmartScreen |
| --- | --- | --- | --- |
| **Azure Artifact Signing** (formerly Trusted Signing) | 9.99 USD a month plus a paid Azure subscription | Organizations in the USA, Canada, the EU and the UK; individuals only in the USA and Canada (check Microsoft's current list) | Warning until reputation builds; then none, also for new versions |
| **OV or individual (IV) certificate** with the issuer's cloud signing (for example SSL.com eSigner, DigiCert KeyLocker, Certum) | about 130 to 400 USD a year, depending on issuer and cloud signing fees; at most 458 days per certificate | Individuals and companies in most countries, after identity checks | Same as above |
| **EV certificate** | about 300 to 700 USD a year | Registered companies | Same as above since 2024, so no longer worth the price |
| **Nothing** | free | everyone | Warning for every version, and blocked by Smart App Control |

The workflow is wired for **Artifact Signing**: it is the cheapest, renews its short-lived
certificates by itself and needs no hardware. If the owner is not eligible, an OV or IV
certificate with cloud signing is the next choice; its issuer's signing tool then replaces the
`signCommand` in the "Prepare signing for Windows" step of `.github/workflows/desktop-app.yml`.

For Artifact Signing the owner creates, in the Azure portal: an Artifact Signing account, an
identity validation, a certificate profile of type *Public Trust*, and an app registration
(Microsoft Entra ID → *App registrations*) with a client secret. The app registration gets the
*Certificate Profile Signer* role on the account.

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `AZURE_TENANT_ID` | the app registration's *Directory (tenant) ID* |
| Secret | `AZURE_CLIENT_ID` | its *Application (client) ID* |
| Secret | `AZURE_CLIENT_SECRET` | the client secret's value |
| Variable | `ARTIFACT_SIGNING_ENDPOINT` | the account's region endpoint, for example `https://weu.codesigning.azure.net` |
| Variable | `ARTIFACT_SIGNING_ACCOUNT` | the account's name |
| Variable | `ARTIFACT_SIGNING_PROFILE` | the certificate profile's name |

Variables are under *Settings → Secrets and variables → Actions → Variables*. The client secret
expires (at most after two years) and has to be renewed in Azure and in the repository.

## Updates

The first version handed to anyone must already be built with the update key and address, or
that copy never updates itself: a build without them has no update check, and only a new install
by hand fixes that. 0.1.0 was built without them.

The app looks for a newer version when it starts and every 12 hours. When there is one it says
so in a bar at the top of the window; nothing is downloaded until the person clicks *Install…*
and then *Install and restart*. The download is checked against the update key's public half,
which is built into the app, before anything is replaced, and its signature must name the version
announced, so an old release cannot be passed off as a new one. On Windows the installer runs
with a progress bar only; on macOS the app is replaced in place. The app then restarts.

### Update key

The owner generates it once, on their own computer, from this repository:

```bash
pnpm --filter @register/desktop tauri signer generate -w ~/.tauri/register-updates.key
```

It asks for a password and writes `register-updates.key` (private) and
`register-updates.key.pub` (public). Keep a backup of the private key and its password somewhere
safe: without them no installed copy can ever be updated again, and everyone has to reinstall by
hand.

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | the whole content of `register-updates.key` |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |
| Variable | `UPDATE_PUBLIC_KEY` | the whole content of `register-updates.key.pub` |
| Variable | `UPDATE_URL` | the `https://` address where `latest.json` will be, for example `https://example.com/register/latest.json` |

`UPDATE_URL` is the one setting that decides where updates come from. Without the private key
the build has no update check, and *Settings → About Register* says "This copy of Register
doesn't look for newer versions". With the key but without the two variables, the build stops.

### Update files

With the key set, a release also contains `latest.json` and `.sig` files. The update address
needs `latest.json` and, in the same folder, the two files it names:
`Register_<version>_universal.app.tar.gz` and `Register_<version>_x64-setup.exe` (with
`_unsigned` if they were). The `.sig` files are already inside `latest.json`. Uploaded by hand,
the two files go first and `latest.json` last, so no app finds an announcement before its files.

### Where to publish them

A private repository's release files cannot be downloaded by the app, so the update files need a
public place. The workflow publishes to the first option below; the others are uploaded by hand.

| Option | Cost | What becomes public | What CI needs |
| --- | --- | --- | --- |
| A public repository holding only releases, for example `register-releases`. `UPDATE_URL` = `https://github.com/<owner>/register-releases/releases/latest/download/latest.json` | free, including downloads | the installers, version numbers and release notes; no source | a token that may write that one repository's releases (a fine-grained token, renewed yearly, or a GitHub App) |
| Making this repository public, with the update files on its releases | free; Actions minutes, including macOS and Windows, become free too | all source code, its history, issues, pull requests and workflow logs | nothing new |
| A static bucket with public read (Google Cloud Storage, S3, or Cloudflare R2) | storage a few cents a month; downloads about 0.12 USD per GB on Google Cloud (free on R2), about 15 MB per person per update | the installers and version numbers | a credential that may write to that bucket only |

The installers hold no secrets: every register is protected by its own invite codes, so anyone
being able to download the app is harmless.

The owner chose the **public releases-only repository**: it costs nothing, keeps the source
private, needs no new cloud account, and its release page doubles as the download page to send to
new members.

### Publishing to a releases repository

The owner's steps, in this order:

1. Create the public repository, for example `register-releases`, with *Add a README file*
   ticked. A release needs a commit to point at, and GitHub's documentation does not say that an
   empty repository works, so give it that first commit.
2. Create a fine-grained personal access token (*Settings → Developer settings → Personal access
   tokens → Fine-grained tokens*): resource owner the account that owns the releases repository,
   *Only select repositories* with that one, and the repository permission *Contents: Read and
   write*, nothing else. It expires on the date chosen there; after that publishing fails with an
   authorization error until a new token replaces the secret. Note the date.
3. In this repository's *Settings → Secrets and variables → Actions*, add the secret
   `RELEASES_REPOSITORY_TOKEN` (the token) and the variable `RELEASES_REPOSITORY` (`owner/name`,
   for example `mcschmitz/register-releases`).
4. Create the update key and set `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
   and `UPDATE_PUBLIC_KEY` (see "Update key").
5. Set `UPDATE_URL` to `https://github.com/<owner>/<releases repository>/releases/latest/download/latest.json`.
   The build stops if it is anything else.
6. Rehearse: *Actions → Desktop app → Run workflow* with *Also create a draft release…* ticked.
   It builds both installers like a release (macOS and Windows minutes) and creates the draft
   `v<version>` titled "(rehearsal)" in the releases repository. Check that it holds the disk
   image, `Register_<version>_universal.app.tar.gz`, `Register_<version>_x64-setup.exe` and
   `latest.json`, then delete the draft. Without the tick a manual start publishes nothing.
   The rehearsal does not show that an installed copy updates; that needs a real update, for
   example 0.1.0 to 0.1.1 on the owner's own machines.
7. Tag the version as under "Version".

With neither setting the workflow publishes nothing. With only one of them, or with the update key
missing, it stops at the start and names what is missing.

What GitHub serves decides how this works:

- The workflow only creates a **draft**. A draft can be seen and downloaded only by people who
  can write to the repository, and its tag does not exist yet, so none of its addresses work for
  anyone else. Installed copies cannot see it.
- **Publishing the draft by hand** (*Edit → Publish release*, with *Set as the latest release*
  ticked and *pre-release* not) is the moment installed copies see the update, because
  `…/releases/latest/download/latest.json` serves only the newest published release that is not
  a pre-release. Check that the new release carries the *Latest* label. Turning a published
  release back into a draft takes the update away again.
- `latest.json` names the files of **its own release**
  (`…/releases/download/v<version>/…`), not the "latest" addresses, which mean something else
  once the next version is published. Those addresses work only after publishing, so a draft
  cannot be used to try an update.
- A failed run can be started again ("Re-run failed jobs" once the cause is fixed). The step
  replaces a draft of the same tag, also one left by a rehearsal, and refuses to touch a tag that
  is already published.
