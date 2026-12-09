# Register

Version and share folders of files that belong together — an Ableton project, a video edit —
without zipping them into a shared drive. The owner connects a cloud bucket (Google Cloud, AWS or
Azure); everyone else joins with an invite code and needs no account anywhere.

Status: early development. See [docs/architecture.md](docs/architecture.md).

## Development

Requires Rust (via rustup), Node 22 and pnpm.

```bash
pnpm install
pnpm moon run :format :lint :test
```
