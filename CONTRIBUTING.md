# Contributing to Register

Thank you for looking. Bug reports, ideas and pull requests are welcome. Register keeps other
people's work, so changes are held to a careful standard: read this page before you start, and
open an issue first for anything larger than a fix, so we can agree on the approach.

## Before you change behaviour

[docs/architecture.md](docs/architecture.md) is the specification. Read the parts your change
touches, and update it in the same pull request when behaviour moves. Its **safety invariants**
are requirements: a change that weakens one needs the owner's agreement first.
[docs/how-it-works.md](docs/how-it-works.md) is the gentler introduction.

## Setting up

You need Rust (through [rustup](https://rustup.rs); `rust-toolchain.toml` picks the version),
Node 22 and pnpm (the version in `package.json`, for example through `corepack enable`). On
Linux, building the desktop app also needs WebKitGTK (`libwebkit2gtk-4.1-dev librsvg2-dev` on
Debian and Ubuntu).

```bash
pnpm install
pnpm moon run :format :lint :test     # every check the pull request runs, and more
cargo fmt --all                        # fix Rust formatting
pnpm --filter @register/desktop format:fix   # fix TypeScript formatting
cargo test -p register-core <name>     # one engine test
```

[moon](https://moonrepo.dev) runs the tasks with the system toolchains; do not add moon toolchain
plugins.

## Trying Register without an account

**The browser preview.** `pnpm --filter @register/desktop dev` serves the app's window at
`http://localhost:1420` with made-up projects and no engine behind it. Add to the address:
`?trial` for the trial banner, `?scenario=empty` for a first start, `?newer=0.2.0` for an
available update, `?others` for other members starting and sharing work a few seconds in,
`?missing` for a project whose folder was renamed (and can use it under its new name), `?returned` for one whose folder came back with
other files, and `?speed=0` to finish transfers at once.

**A trial on one computer.** Started with `--local-storage` and `--local-keychain`, the app keeps
registers in a local folder without contacting a storage provider and marks its window as a
trial. It refuses real setup and invite codes in this mode. Each `--local-keychain` folder
stands for one computer, so two members can run side by side:

```bash
cd apps/desktop
pnpm tauri build --debug --no-bundle
../../target/debug/register-desktop --local-storage /tmp/trial/storage --local-keychain /tmp/trial/alex
../../target/debug/register-desktop --local-storage /tmp/trial/storage --local-keychain /tmp/trial/mia
```

Create a register in the first window (no setup code is needed), invite someone under *People*,
and paste the code into *Join with an invite code* in the second. Removing someone's access in a
trial only takes them off the list. Download a project in both windows and change a file in one
to see who is working on what; each trial window checks every minute while in front.

The command line takes the same flags: `cargo run -p register-cli -- --help`.

## Tests

- Engine tests use `object_store`'s in-memory or local-filesystem backends and temporary
  folders. No network, no real cloud accounts.
- Run the offline setup tests with `cargo test -p register-core --test setup_scripts`. They
  need Bash and Python 3. On Windows, put Git for Windows and `python.exe` on PATH. The tests
  use Git Bash and temporary stand-ins for the providers, pnpm and GitHub. Only the Amazon
  tests that send SIGHUP to simulate a closing terminal need Unix. Each script has a
  one-minute limit. A timeout stops its process group on Unix or its job object on Windows.
- One test per behaviour. Do not test third-party libraries, or repeat a cheaper test at a
  slower level.
- Code that touches paths, file metadata or the keychain must work on Linux, macOS and Windows.
  Before a release, try the name rules on real disks: names that differ only by case or accent
  encoding on case-insensitive APFS and HFS+, and a register folder reached through its Windows
  short name (`REGIST~1`), must be reported or refused.
- The `emulators` test runs the storage code against fake-gcs-server, MinIO and Azurite.
  The [cloud tests](docs/cloud-tests.md) use dedicated Google Cloud and Amazon buckets.
  A plain `cargo test` skips both suites. Run `cargo test --locked -p register-cli --bin register`
  to check two-person sharing, recovery after an interruption and how the CLI handles input
  and output. These tests need no secrets or network storage.

### Line coverage

On pushes to `development`, the [unit tests](.github/workflows/unit-tests.yml) measure two
percentages on Linux. A combined number would mostly reflect the larger Rust codebase.
Pull requests skip instrumentation. Neither percentage blocks a change. One measurement
gives us a baseline but tells us little about how much the numbers normally vary.

- **Core** uses cargo-llvm-cov for `register-core` unit tests and the offline `owner_access`
  and `two_members` integration tests. It excludes dependencies, build output, separate test
  files and provider fakes. LLVM counts inline tests in the source files they exercise.
  The command line, native desktop shell, setup scripts and live storage tests are outside
  this measurement.
- **UI** uses Vitest's V8 provider for TypeScript and React under `apps/desktop/src`,
  including files no test imports. It skips declarations, tests, test helpers, the browser
  preview engine, the entry point and the adapter that calls the native window commands.

After both suites pass, a separate job writes only `core.json` and `ui.json` to the
`coverage` branch when the displayed values change. [Shields](https://shields.io/badges/endpoint-badge)
can render those two public files without an account or an upload token.
[Codecov](https://docs.codecov.com/docs/pull-request-comments) could also show how a pull
request changes coverage. For two totals we can keep the detailed reports on the runner
and skip uploading them to another service.

To reproduce the measurements from the repository root, run these commands after `pnpm install`.
The last command prints the two badge records.

```sh
rustup component add llvm-tools-preview
cargo install --locked cargo-llvm-cov@0.9.4
cargo llvm-cov --locked -p register-core --lib --test owner_access --test two_members \
  --ignore-filename-regex '/fake\.rs$' --json --summary-only --output-path target/core-coverage.json
pnpm --filter @register/desktop test --coverage
node .github/coverage.mjs
```

## Dependency audits

The [Dependency audit](.github/workflows/dependency-audit.yml) workflow checks the default
branch every Monday and pull requests that change either lockfile or the workflow itself.
You can also run it from Actions. To reproduce the checks locally, run these commands from
the repository root with cargo-audit 0.23.0 installed.

```sh
cargo audit --file Cargo.lock --deny yanked
pnpm audit
```

Known vulnerabilities and yanked Rust releases fail the checks. Unmaintained crates produce
warnings. Trace a warning with `cargo tree --locked --workspace --target all -i CRATE` before
deciding whether to replace a direct dependency or update a package that brings it in.

## Optional maintenance checks

Run these from the repository root to compare two revisions with the same tools.
Installing cargo-shear needs a newer compiler than the workspace uses. Use the stable
toolchain for that install only.

```sh
(cd apps/desktop && FALLOW_TELEMETRY=0 pnpm dlx fallow@3.57.0 --no-cache -f json --pretty)
cargo +stable install --locked cargo-shear@1.14.1
cargo shear --locked --check-test-targets --format json
cargo clippy --locked --workspace --all-targets -- -W clippy::cognitive_complexity -W clippy::too_many_lines
```

Check consumers before removing a symbol. Fallow's production scan excludes tests, and
the screenshot script uses `pngquant` from the system. Fallow estimates coverage here.
Inspect the behaviour each test protects before combining cases with similar code.

## Conventions

- Comments and doc comments only where a name cannot say it.
- Text people see in the app avoids Git words (commit, push, pull, merge, branch) and cloud
  jargon (bucket, blob, credential). Say "share", "version", "storage", "access".
- Never log, print or serialize keys, setup codes or invite codes.
- Keep private conversations, prompts and session links out of commits, pull requests, issues
  and comments. Check screenshots and pasted output for personal details before sharing.
  You can credit an AI tool by name.
- Documentation does not point to issue or pull request numbers unless nothing else can say it;
  describe the thing instead.

## Pull requests

- Open pull requests into `development`, the default branch. `main` holds what was released.
- Describe in a few lines what changed and what you could not verify.
- Keep the documentation true: a change to behaviour or to the window updates the README, the
  user guide and "How Register works" in the same pull request, and retakes the screenshots it
  affects (see [Screenshots](#screenshots)).
- A change people will notice adds a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md), in
  plain words, under the heading that fits (Added, Changed, Deprecated, Removed, Fixed, Security).
- Every pull request runs the engine and window unit tests and the offline CLI tests on Ubuntu.
  Pull requests into `main` also run the full checks on Linux, macOS and Windows and the storage
  emulators. Every push to `development` and `main` repeats the fast tests and, while the
  repository is public, the full checks. The CI badge in the README shows the full checks on
  `development`.
- Releases and their signing and update setup are described in [docs/releasing.md](docs/releasing.md).

Instructions for coding agents are in [AGENTS.md](AGENTS.md) and [.agents/](.agents/); they say
the same as this page, more tersely.

## Screenshots

The images in `docs/images/` come from the browser preview. After a change to the window, take
them again:

```bash
pnpm --filter @register/desktop exec playwright install chromium   # once
pnpm --filter @register/desktop screenshots                        # all, or name some: screenshots hero clash
```

The script starts the preview itself, uses a fixed clock and the made-up projects, and
compresses the images with `pngquant` when it is installed. Look at each image before committing
it.

## Licence

By contributing you agree that your contribution is published under the
[GNU General Public License, version 3](LICENSE), like the rest of Register.
