# Register

Desktop app that versions shared project folders (Ableton first) in a cloud bucket the owner
controls. `docs/architecture.md` is the spec: read it before changing behaviour and update it in
the same change when behaviour moves.

## Commands

```
pnpm install
pnpm moon run :format :lint :test     # platform checks
cargo fmt --all                        # fix formatting
cargo test -p register-core <name>
```

moon runs with the system toolchains (`rust-toolchain.toml`, `packageManager`); do not add
moon toolchain plugins.

## Conventions

- The safety invariants in `docs/architecture.md` are requirements. A change that weakens one
  needs the owner's sign-off first.
- Engine tests use `object_store`'s in-memory or local-filesystem backends and temp dirs. No
  network, no real cloud accounts.
- One test per behaviour. Do not test third-party libraries or repeat a cheaper test at a slower
  level.
- What belongs to one storage provider is named after it, Google Cloud included:
  `setup/<provider>`, `crates/register-core/src/provision/<provider>` behind the `Provisioner`
  trait, and `crates/register-core/tests/setup_scripts/<provider>.rs`. Parts the providers share
  go next to them, not into one provider's files.
- Comments and doc comments only where a name cannot say it. No header comments restating the
  file or function name.
- Prefer short source files, Rust and TypeScript alike. When a file that is not a test grows past
  about 600 lines, look for a part that stands on its own and give it its own module. This is a
  recommendation, not a limit: do not split a file only to meet the number.
- Before opening a pull request, read `.agents/rules/pull-requests.md`.
- Every pull request keeps the documentation true. When behaviour or the window changes, update
  `README.md`, `docs/user-guide.md` and `docs/how-it-works.md` in the same change, and retake the
  screenshots it affects with `pnpm --filter @register/desktop screenshots hero clash …` (the
  script's names; no names retakes all). Look at each new image before committing it.
- User-facing text avoids Git vocabulary and cloud jargon.
- Documentation does not refer to issue or pull request numbers unless nothing else can say it:
  describe the thing instead.
- Never log, print or serialize credentials or invite codes.
- Keep prompts, transcripts, session links and private discussions out of tracked files,
  commit messages, pull requests, issues and comments. Check generated text and screenshots
  before sharing. AI attribution is welcome without a session link.
- Every pull request runs the core and UI unit tests and offline CLI tests on Ubuntu when
  opened, reopened or updated with new commits. Pull requests targeting `main` also run full
  Linux, macOS and Windows checks and the storage emulator suite on Linux. Pushes to
  `development` and `main` repeat the fast tests and, while the repository is public, the full
  checks. The latter are skipped on private repository pushes to save macOS and Windows minutes.
  Started by hand, the `CI` workflow runs the same full checks on `development` or on a branch
  that already contains this manual trigger. Each platform's checks stop after 45 minutes.
  Code touching paths, file metadata or the keychain must work on all three, and so must the
  tests of the setup scripts, though the scripts themselves run only in the providers' Linux
  terminals. Those tests are `crates/register-core/tests/setup_scripts`, one file per script
  folder, and run each script through its `run.rs`, which stops a script after a minute.
- `Dependency audit` runs `cargo audit --file Cargo.lock --deny yanked` and `pnpm audit` on
  Mondays, on pull requests changing either lockfile or the workflow, and on manual runs.
- The `Desktop app` workflow builds installers on a `v*` tag push or a manual dispatch; a tag
  must match the version in `Cargo.toml` and also publishes a release, and with update
  publishing set up uploads the update files. `docs/releasing.md`
  covers signing, updates and their secrets.
