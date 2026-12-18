# Pull requests

- Description: a few lines on what changed and what was not verified.
- A change people will notice adds a line under `Unreleased` in `CHANGELOG.md`, in plain words
  and under the heading that fits (Added, Changed, Deprecated, Removed, Fixed, Security).
- Open feature pull requests into `development`. Opening or reopening any pull request and
  pushing commits to it runs the Rust core and UI unit tests and offline CLI tests on Ubuntu.
- Changes to either lockfile or the dependency audit workflow also run both dependency audits.
- Open a pull request from `development` into `main` to promote a release batch. Every pull
  request targeting `main` also runs full checks on all three platforms and the emulators.
- After a merge, the push to `development` or `main` runs the unit tests again, and the full
  checks too while the repository is public; the README's CI badge shows the full checks on
  `development`.
