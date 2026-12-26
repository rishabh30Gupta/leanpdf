# Contributing

Bug reports, fixes and new features are welcome.

## Reporting a problem

- **Bugs and feature requests:** open an issue at <https://github.com/rishabh30Gupta/leanpdf/issues>. For a
  rendering bug, include the smallest HTML that shows it, and say what you expected to see.
- **Security problems:** do not open a public issue. Follow [SECURITY.md](SECURITY.md).

## Making a change

1. Fork the repository and create a branch from `main`.
2. Make the change, with a test (see below).
3. Run the same checks as CI:

   ```bash
   cargo fmt --all
   cargo test --release --workspace
   cargo clippy --release --workspace --all-targets -- -D warnings
   ```

4. Open a pull request against `main`.

The pull request is squash-merged, so its title becomes the commit message and decides the next release. It
must follow [Conventional Commits](https://www.conventionalcommits.org/):

| Title | Effect |
|---|---|
| `fix: ...` | a bug fix: next patch release |
| `feat: ...` | a new feature: next minor release |
| `docs:`, `test:`, `refactor:`, `ci:`, `chore:` | no release |

An optional scope goes in brackets, for example `fix(server): ...`.

## Tests are required

**Every new feature and every bug fix comes with a test** that fails without the change and passes with it.
A pull request that changes behaviour without a test is not merged.

- Layout and CSS behaviour: `tests/layout_rules.rs` and `tests/features.rs`
- Whole documents: `tests/render.rs`
- Hostile or malformed input, and limits: `tests/hostile.rs`
- The Python binding: `tests/python/test_leanpdf.py`

## What a pull request must pass

Merging into `main` requires these checks, run automatically on every pull request:

- tests on Linux and Windows, and on the minimum supported Rust version
- line coverage of at least 80% (`cargo llvm-cov`)
- `cargo fmt --check` and Clippy with warnings treated as errors
- a reproducible build: the same source built twice gives identical binaries
- a PDF validity check on the examples, and the Python wheel build
- dependency audits (cargo-deny, cargo-audit, OSV-Scanner, dependency review)
- CodeQL, Gitleaks and zizmor
- the Conventional Commit title check

## Coding style

- Rust code follows the [Rust Style Guide](https://doc.rust-lang.org/style-guide/), applied by `rustfmt` with
  the settings in `rustfmt.toml` (120-column lines). CI fails if `cargo fmt --check` finds a difference.
- Code must pass Clippy's default lints with `-D warnings`, and public APIs follow the
  [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/).

## Code guidelines

- No `unsafe` code in the renderer (it is forbidden by `#![forbid(unsafe_code)]`).
- Never read files or fetch URLs while rendering: see the threat model in [SECURITY.md](SECURITY.md).
- Any new input that can grow (sizes, counts, nesting) needs a limit and a test in `tests/hostile.rs`.
- New dependencies must have a licence allowed by `deny.toml`.

## Licence and sign-off

By contributing, you agree that your contribution is licensed under the project's licence, MIT OR
Apache-2.0, without any additional terms or conditions, and you certify that you have the right to submit it
under that licence, as set out in the [Developer Certificate of Origin](https://developercertificate.org/).
You can record this by adding a `Signed-off-by` line to your commits (`git commit -s`).

Everyone taking part is expected to follow the [code of conduct](CODE_OF_CONDUCT.md). How decisions are made is
described in [GOVERNANCE.md](GOVERNANCE.md).
