<!-- Title: a Conventional Commit, for example "fix: what changed" or "feat(server): what changed". See CONTRIBUTING.md. -->

## What this changes


## Checklist

- [ ] A test covers the change (it fails without the change), or this is docs/CI only
- [ ] `cargo fmt --all` leaves nothing to change
- [ ] `cargo test --release --workspace` passes
- [ ] `cargo clippy --release --workspace --all-targets -- -D warnings` passes
