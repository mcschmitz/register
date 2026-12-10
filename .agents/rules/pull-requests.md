# Pull requests

- Description: a few lines on what changed and what was not verified.
- Open feature pull requests into `development`. Merging one runs the Rust core and UI unit
  tests on Ubuntu against the merged revision.
- When a release batch is ready, open a pull request from this repository's `development`
  branch into `main`. Each update to that pull request runs all three platforms and the emulators.
