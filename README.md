# Register

Version and share folders of files that belong together — an Ableton project, a video edit, a
brand design package — without zipping them into a shared drive. The owner connects a cloud
bucket (Google Cloud, AWS or Azure); everyone else joins with an invite code and needs no account
anywhere.

Status: early development. See [docs/architecture.md](docs/architecture.md), and
[docs/releasing.md](docs/releasing.md) for installers, signing and updates.

## Development

Requires Rust (via rustup), Node 22 and pnpm.
On Linux, building the desktop app also needs the WebKitGTK packages
(`libwebkit2gtk-4.1-dev librsvg2-dev` on Debian and Ubuntu).

```bash
pnpm install
pnpm moon run :format :lint :test
```

`pnpm --filter @register/desktop dev` serves the app's screens in a browser with made-up projects
(add `?trial` to the address to see the trial banner, `?scenario=empty` for a first start,
`?newer=0.2.0` for an available update, `?others` for other members starting and sharing work a
few seconds in).

Ubuntu runs the Rust core and UI unit tests on every pull request, including each new push.
Pull requests targeting `main` also run full checks on Linux, macOS and Windows and the Linux
storage emulator suite. The `checks / Required CI` job reports their combined result.
Run **CI** manually for `development`, or for a branch that already contains this manual trigger,
to get the same full checks without a pull request.
See the [pull request guidelines](.agents/rules/pull-requests.md).

To build installers, tag the release commit on `main` `v<version>` (the version in `Cargo.toml`,
for example `v0.1.0`) and push the tag: **Desktop app** builds the macOS disk image and Windows
installer and creates a draft release with them. Run **Desktop app** manually for a selected ref
to get the same files from the workflow run's artifacts within 14 days. Signing and updates are
optional; [docs/releasing.md](docs/releasing.md) says what each needs.

## Trying the app without a cloud account

Started with `--local-storage` and `--local-keychain`, the app keeps registers in a folder on this
computer instead of a bucket, and marks its window as a trial. It refuses real setup and invite
codes in this mode. Each `--local-keychain` folder stands for one computer and holds its list of
registers, so two members can run side by side:

```bash
cd apps/desktop
pnpm tauri build --debug --no-bundle
../../target/debug/register-desktop --local-storage /tmp/trial/storage --local-keychain /tmp/trial/alex
```

Create a register in the app (no setup code is needed in a trial), open "People" and invite
someone: copy the invite code or save it as a file. Start a second window as the other computer

```bash
../../target/debug/register-desktop --local-storage /tmp/trial/storage --local-keychain /tmp/trial/mia
```

and paste the code into "Join with an invite code" there. Removing someone's access in a trial
only takes them off the list: a local folder cannot turn anyone away.

To see who is working on what, download a project in both windows and change a file in it in
one member's folder. Within a minute the other window shows them working on it; change a file in
that member's folder too and their window says both of you are changing it. Share from one
window and the other tells about the new version. While a window is in the background, it also
uses the system's notifications (each trial window looks in every minute while in front, every
five minutes behind).

## Licence

Copyright (C) 2026 mcschmitz

Register is free software: you can redistribute it and/or modify it under the terms of the GNU
General Public License, version 3, as published by the Free Software Foundation. It is
distributed in the hope that it will be useful, but without any warranty; without even the
implied warranty of merchantability or fitness for a particular purpose. See
[LICENSE](LICENSE) for the full text.
