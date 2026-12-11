<p align="center">
  <img src="apps/desktop/public/icon.svg" width="88" height="88" alt="">
</p>

<h1 align="center">Register</h1>

<p align="center">
  Keep every version of the project folders you share with other people, in online storage you own.<br>
  Made for Ableton Live projects first, and for any folder of files that belong together.
</p>

<p align="center">
  <a href="https://github.com/mcschmitz/register/actions/workflows/ci.yml?query=branch%3Adevelopment+event%3Apush"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/mcschmitz/register/ci.yml?branch=development&event=push&label=CI"></a>
  <a href="https://github.com/mcschmitz/register/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/mcschmitz/register"></a>
  <img alt="Platforms: macOS and Windows" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows-4c6e5a">
  <a href="LICENSE"><img alt="Licence: GPL-3.0" src="https://img.shields.io/github/license/mcschmitz/register"></a>
</p>

<p align="center">
  <a href="#getting-started">Getting started</a> ·
  <a href="docs/user-guide.md">User guide</a> ·
  <a href="docs/how-it-works.md">How it works</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

![Register showing a shared Ableton project: a newer version from Alex is waiting, and Sam is working on it right now](docs/images/hero.png)

Register is a desktop app for macOS and Windows. One person, the owner, sets up storage in
their own Google account once. Everyone else joins with an invite code and needs no account
anywhere. Each project folder gets a history: who shared what, when, and with which note, and any
earlier version can be brought back. There is no Register server in between, and no subscription.

> [!NOTE]
> Register is early software (version 0.1). Use it with people you trust and with projects you
> also keep a copy of elsewhere. See [Status](#status-and-roadmap) for what has and has not been
> tried yet.

## What it does

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>Share a version with a note</strong><br>
      Register lists what changed in your folder. Share it, and everyone gets it as the next
      version, with your note next to it.<br><br>
      <img src="docs/images/share.png" alt="Sharing two changed files as version 4 with a note">
    </td>
    <td width="50%" valign="top">
      <strong>Add several projects at once</strong><br>
      Tick the folders, write one note, and keep working: each project shows how far it got and
      about how long is left. <em>New since 0.1.0; arrives with the next version.</em><br><br>
      <img src="docs/images/progress.png" alt="One project being sent with 777 MB to go, two more waiting their turn">
    </td>
  </tr>
  <tr>
    <td valign="top">
      <strong>See who is working on what</strong><br>
      The list shows who has changes they have not shared yet, and tells you when you start
      changing a project someone else is changing too.<br><br>
      <img src="docs/images/activity.png" alt="A notice that Sam is also changing Midnight Drive, and a list of new versions">
    </td>
    <td valign="top">
      <strong>Go back to any earlier version</strong><br>
      Restoring makes your folder match an old version and shares that as a new one. Nothing is
      removed from the history.<br><br>
      <img src="docs/images/restore.png" alt="Restoring version 4, with the files that will change">
    </td>
  </tr>
  <tr>
    <td valign="top">
      <strong>Two people changed the same file</strong><br>
      Files like Live Sets cannot be combined, so Register asks what to keep. The safe choice
      keeps both, side by side.<br><br>
      <img src="docs/images/clash.png" alt="Choosing between keeping both, keeping mine or using the other person's file">
    </td>
    <td valign="top">
      <strong>A trash for everyone</strong><br>
      A project in the trash can be put back by anyone until it is erased for good, 30 days
      later unless the owner chooses otherwise.<br><br>
      <img src="docs/images/trash.png" alt="A project in the trash, with the date it will be erased and a Put back button">
    </td>
  </tr>
</table>

For Ableton Live projects, Register leaves out the analysis and backup files Live makes again by
itself, and warns before sharing when a set uses samples that are missing or lie outside the
project folder, so the others would not get them.

The screenshots show the app's preview with made-up projects.

## How it works

```mermaid
flowchart LR
    subgraph owner_google["The owner's Google account"]
        storage[("Online storage<br/>every version of every project")]
    end
    owner["Owner's computer<br/>Register"] <-- "files and versions" --> storage
    alex["Alex's computer<br/>Register"] <-- "files and versions" --> storage
    sam["Sam's computer<br/>Register"] <-- "files and versions" --> storage
```

Each person's copy of Register talks straight to the owner's storage at Google, with its own
key. There is no Register server and no Register account: the owner pays Google for the space,
decides who gets in, and can take anyone's access away again. A file that did not change is
stored once, however many versions contain it.

[How Register works](docs/how-it-works.md) explains versions, sharing at the same time and the
trash in more detail.

## Getting started

### Download

Installers for macOS 12 or later (Apple silicon and Intel) and Windows 10 and 11 (64-bit) are on
the [releases page](https://github.com/mcschmitz/register/releases). They are not signed yet, so
the first start needs one confirmation: on macOS, *System Settings → Privacy & Security → Open
Anyway*; on Windows, *More info → Run anyway*.

### If you set up a register

You are the owner: the projects are kept in your Google account and you invite the others.

1. In Register, choose **Create a register**. It walks you through setting up storage at Google:
   you copy one command into a Google page and paste one code back. It takes about ten minutes
   and needs a Google account with a payment method.
2. Name the register and choose a folder on your computer for it.
3. Open **People** and invite each person. Send them the invite code, and its passphrase a
   different way, for example by phone.

### If you were invited

1. Install Register.
2. Choose **Join with an invite code**, paste the code and the passphrase, and choose a folder.
   That is all: you need no account.

The [user guide](docs/user-guide.md) covers each step, everyday use, and what to do when
something goes wrong.

### Look around first

The app's screens run in a browser with made-up projects, and a trial mode keeps everything in a
folder on one computer instead of at Google. Both need the source code; see
[Trying Register without an account](CONTRIBUTING.md#trying-register-without-an-account).

## What Register promises about your files

- **It never throws away work nobody else has.** Before it replaces or removes a file with
  changes that were never shared, it moves the file to *Backups*.
- **History is never rewritten.** Every version stays. Going back to an old one adds a new
  version on top.
- **Nobody's sharing silently replaces yours.** When two people share at the same time, the
  second is told and gets the other version first. Where both changed the same file, they choose
  what to keep.
- **Every file it downloads is checked** against what was shared before it goes into your folder.
- **Keys stay in your computer's password storage**, never in files, logs or shared versions.

And where its limits are:

- Files are not encrypted on your computer before they are sent. Google, and anyone holding the
  owner's access, can read them.
- Everyone in a register can read every project in it. Someone who turns against the others can
  delete things; Google keeps deleted files for 7 days, so the owner can bring them back.
- Whoever holds an invite code (and its passphrase, if it has one) can join as that person until
  the owner removes them.
- Empty folders, and some file properties such as the executable flag, are not kept in a version.

The [threat model](docs/threat-model.md) goes through who could do harm, what Register stops,
and how the owner recovers.

## What it costs

Register itself is free. Google bills the owner directly for the storage, at Google's prices
(December 2026, for storage in North America):

| | Price |
| --- | --- |
| Space the projects take | about $0.02 per GB a month |
| Downloads | about $0.12 per GB |

A register of 50 GB that people download 50 GB from each month costs about $7 a month. A small
register stored in North America stays within Google's free allowance of 5 GB of space and
100 GB of downloads a month. Members pay nothing. The details are in
[setup/google/README.md](setup/google/README.md#what-it-costs).

## Status and roadmap

Register 0.1.0 is the first version. Its owner has set up storage at Google, added projects and
shared work with it for real. Not tried yet on real computers:

- a second person joining from another computer and working alongside,
- installing an update (0.1.0 does not look for newer versions; install the next one by hand),
- Windows with a register inside a OneDrive folder.

Google Cloud is the only storage so far, and the installers are not signed. Planned:

- Amazon S3 ([#14](https://github.com/mcschmitz/register/issues/14)) and Azure
  ([#15](https://github.com/mcschmitz/register/issues/15)) as storage
- registers kept in a synced folder such as Dropbox, Google Drive or iCloud Drive
  ([#51](https://github.com/mcschmitz/register/issues/51))
- opening an existing register as its owner on a second computer
  ([#48](https://github.com/mcschmitz/register/issues/48))

All open plans are in the [issues](https://github.com/mcschmitz/register/issues). What changed in
each version is in the [changelog](CHANGELOG.md).

## Building from source and contributing

Register is written in Rust (the engine, the command line and the app's back end) and
TypeScript with React (the app's window), on [Tauri](https://tauri.app). With Rust, Node 22 and
pnpm installed:

```bash
pnpm install
pnpm moon run :format :lint :test
pnpm --filter @register/desktop tauri build
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the details and how pull requests work here.
[docs/](docs/README.md) says what to read for which question.

## Security

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md), not in a
public issue.

## Licence

Copyright (C) 2026 mcschmitz

Register is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License, version 3, as published by the Free Software Foundation. It is
distributed in the hope that it will be useful, but without any warranty; without even the
implied warranty of merchantability or fitness for a particular purpose. See
[LICENSE](LICENSE) for the full text.
