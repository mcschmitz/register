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
- Comments and doc comments only where a name cannot say it. No header comments restating the
  file or function name.
- Before opening a pull request, read `.agents/rules/pull-requests.md`.
- User-facing text avoids Git vocabulary and cloud jargon.
- Never log, print or serialize credentials or invite codes.
- Feature pull requests target `development`. CI checks the affected projects on Linux and
  runs emulators for storage changes. Docs alone need only the scope and required CI jobs.
  Label a feature pull request `all-platforms` for a full run. Promotions
  from this repository's `development` to `main` always run all three platforms and the emulators.
  Code touching paths, file metadata or the keychain must work on all three.
- The `Desktop app` workflow builds installers on a `v*` tag push or a manual dispatch.
