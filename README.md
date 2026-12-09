# Register

Version and share folders of files that belong together — an Ableton project, a video edit, a
brand design package — without zipping them into a shared drive. The owner connects a cloud
bucket (Google Cloud, AWS or Azure); everyone else joins with an invite code and needs no account
anywhere.

Status: early development. See [docs/architecture.md](docs/architecture.md).

## Development

Requires Rust (via rustup), Node 22 and pnpm.
On Linux, building the desktop app also needs the WebKitGTK packages
(`libwebkit2gtk-4.1-dev librsvg2-dev` on Debian and Ubuntu).

```bash
pnpm install
pnpm moon run :format :lint :test
```

`pnpm --filter @register/desktop dev` serves the app's screens in a browser with made-up projects
(add `?trial` to the address to see the trial banner, `?scenario=empty` for a first start).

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

Create a register in the app (no setup code is needed in a trial). The members screen is not built
yet, so invite with the command line, which uses the same placeholders:

```bash
cargo run -p register-cli -- --local-storage /tmp/trial/storage --local-keychain /tmp/trial/alex \
  -C <register folder> invite Mia
../../target/debug/register-desktop --local-storage /tmp/trial/storage --local-keychain /tmp/trial/mia
```

and paste the code into "Join with an invite code" in the second window.
