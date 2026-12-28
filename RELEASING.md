# Releasing

Releases are automatic. Nobody bumps versions, writes changelogs, builds or uploads anything by hand.

## How a change becomes a release

1. **Title pull requests in Conventional Commits form.** The [PR title check](.github/workflows/pr-title.yml)
   enforces it, and the title becomes the commit message when the PR is squash-merged.

   | Title | Means | Next version from 0.1.0 |
   |---|---|---|
   | `fix: ...`, `fix(server): ...` | a bug fix | 0.1.1 |
   | `feat: ...` | a new feature | 0.2.0 |
   | `feat!: ...` | a breaking change (minor while below 1.0) | 0.2.0 |
   | `perf:`, `security:`, `deps:` | listed in the changelog | 0.1.1 |
   | `docs:`, `ci:`, `chore:`, `refactor:`, `test:`, `build:`, `style:` | not released on their own | none |

   Dependabot titles its updates `fix(deps)` and `fix(docker)`, so dependency and base-image updates are
   released too; GitHub Actions updates are `ci` and are not.

2. **A release pull request appears.** After each merge to `main`, the [Release PR workflow](.github/workflows/release-please.yml)
   (release-please) keeps one pull request called `chore: release X.Y.Z` up to date. It bumps the version in
   `Cargo.toml`, `Cargo.lock`, `version.txt` and `.release-please-manifest.json`, and adds the changes to
   `CHANGELOG.md`.

3. **It merges itself once its checks pass** (see "Automatic merges" below; label it `hold` to wait and merge
   it yourself). release-please then creates the `vX.Y.Z` tag and a GitHub release whose
   notes are the changelog. The tag starts the [Release workflow](.github/workflows/release.yml), which adds:
   - `leanpdf` and `leanpdf-server` binaries for Linux x86_64 and arm64 (static), macOS arm64 and Windows x86_64
   - Python wheels for the same platforms, plus the source distribution
   - `SHA256SUMS`, with signed build provenance for every file
   - `SHA256SUMS.sigstore.json`, a cosign signature of `SHA256SUMS`, and `leanpdf-X.Y.Z.intoto.jsonl`, the build
     provenance as a file ([Sign release](.github/workflows/sign-release.yml))
   - the container image `ghcr.io/rishabh30gupta/leanpdf-server`, tagged `X.Y.Z`, `X.Y` and `latest`, signed
     with cosign
   - the release on PyPI, and on crates.io once that is switched on

   GitHub's macOS runners are sometimes unavailable for hours. Then the release goes out without the macOS files
   and says so in its notes; every Linux and Windows file is required.

You can still release by hand: set the version in `[workspace.package]` in `Cargo.toml`, run `cargo check`,
merge, then push a matching `vX.Y.Z` tag. Running the Release workflow by hand (Actions → Release → Run
workflow) is a dry run: it builds every file and publishes nothing.

## Automatic merges

The [Auto-merge workflow](.github/workflows/auto-merge.yml) runs every hour and turns on GitHub's auto-merge for
every open Dependabot pull request, for the release pull request, and for a contributor's pull request once the
owner has approved its latest commit. GitHub merges each one as soon as all the checks below have passed on it; if
any fails, or the branch conflicts with `main`, the pull request stays open for a person. So a security advisory
against a dependency or the base image goes from Dependabot's pull request to a published release with no one
involved, and only through the same tests and scans as any other change.

- **Contributors' pull requests:** checks run on them straight away (Settings → Actions → General asks for
  approval only for accounts that are new to GitHub). Review it, press **Approve**, and it merges within the hour
  once it is green. If the author pushes again, GitHub turns auto-merge off and dismisses the approval, so the new
  commits are reviewed too.
- **Up to date with `main`:** a pull request must be up to date with `main` before it merges, so two that each pass
  alone cannot break `main` together. The workflow updates waiting pull requests that have fallen behind, which
  runs their checks again; a fork that does not allow edits by maintainers has to be updated by its author.
- **Stop one:** add the label `hold` before it merges.
- **What is not automatic:** a vulnerability in leanpdf's own code (CodeQL, fuzzing) needs a fix written by a
  person, and a dependency update that breaks a check needs one too.

`main` is protected by a ruleset (Settings → Rules → Rulesets → `main`): changes only through pull requests, no
force pushes or deletion, branches up to date with `main`, and these checks must pass, reported by GitHub Actions (and the last one by code scanning):

| Workflow | Required checks |
|---|---|
| CI | `Tests (ubuntu-latest)`, `Tests (windows-latest)`, `Clippy`, `Formatting (rustfmt)`, `Test coverage` (90% of lines and 80% of branches or more), `Reproducible build`, `Minimum Rust version`, `PDF validity`, `Python wheel` |
| Security | `Advisories, licences, sources (cargo-deny)`, `RustSec advisories (cargo-audit)`, `OSV vulnerability database (OSV-Scanner)`, `New dependencies in this pull request`, `Committed secrets (Gitleaks)`, `Workflow security (zizmor)`, `Code scanning (CodeQL) (rust)`, `Code scanning (CodeQL) (actions)` |
| Code scanning | `CodeQL`, which GitHub's code scanning posts and fails when a pull request adds a new alert |
| PR title | `Conventional title` |

macOS tests run but are not required, because GitHub's macOS runners are sometimes unavailable for hours. The
container build and the fuzzer run only when the code they cover changes, so they are not required either; they
still block a merge when they run and fail, because auto-merge waits for every check that runs. If you rename a
job, update the ruleset, or pull requests will wait for a check that never comes.

## Daily security scans

- [Security](.github/workflows/security.yml): RustSec, OSV and cargo-deny against `Cargo.lock`, every day.
- [Image scan](.github/workflows/image-scan.yml): Trivy against the published `latest` and `main` images,
  every day. The server binary is built with cargo-auditable, so the scan covers its Rust crates as well as the
  base image. Results go to the Security tab; a fixable high or critical finding fails the run and opens an
  issue labelled `security`, which the next clean scan closes.

## One-time setup

### 1. The release app (needed for the release pull requests)

A tag created with a workflow's own token doesn't start other workflows, so release-please acts as a small
GitHub App that only this repository uses.

1. Create the app: profile picture → Settings → Developer settings → GitHub Apps → New GitHub App.
   - Name: for example `leanpdf-release`. Homepage URL: the repository's URL.
   - Webhook: untick **Active**.
   - Repository permissions: **Contents** read and write, **Pull requests** read and write, **Issues** read and
     write (for the release labels). Leave everything else at no access.
   - Where can it be installed: **Only on this account**.
2. On the app's page, note its **Client ID**, then under Private keys choose **Generate a private key**. A
   `.pem` file downloads.
3. Install the app (Install App in its left menu) on **Only select repositories → leanpdf**.
4. In the repository: Settings → Secrets and variables → Actions.
   - Variables tab: new variable `RELEASE_APP_CLIENT_ID`, the Client ID.
   - Secrets tab: new secret `RELEASE_APP_PRIVATE_KEY`, the whole contents of the `.pem` file. Then delete the
     `.pem` file from your computer.
5. Settings → General → Pull Requests: allow **squash merging** with the default commit message set to
   **Pull request title**, so each merge lands as one Conventional Commit.

Until steps 1 to 4 are done, the Release PR workflow only prints a notice.

### 2. PyPI

The repository has a `pypi` environment that only `v*` tags can deploy to. PyPI trusts this repository's
release workflow through GitHub's OIDC identity, so no PyPI token is stored anywhere.

1. Sign in to pypi.org (create an account and turn on two-factor authentication if needed).
2. Your account → Publishing → **Add a new pending publisher**, on the GitHub tab:
   - PyPI project name: `leanpdf`
   - Owner: `rishabh30Gupta`
   - Repository name: `leanpdf`
   - Workflow name: `release.yml`
   - Environment name: `pypi`
3. Set the repository variable `PUBLISH_PYPI` to `true` (Settings → Secrets and variables → Actions →
   Variables).

The next release then creates the project on PyPI and uploads the wheels and source distribution.

### 3. crates.io (optional)

1. Publish the first version by hand with `cargo publish -p leanpdf`, since crates.io can only add a trusted
   publisher to a crate that already exists. Then, in the crate's settings on crates.io, add a trusted
   publisher: repository `rishabh30Gupta/leanpdf`, workflow `release.yml`, environment `crates-io`.
2. Create the environment `crates-io` in the repository, limited to `v*` tags like `pypi`.
3. Set the repository variable `PUBLISH_CRATES` to `true`.

### The container image on GHCR

The `leanpdf-server` package is public. If a new package is ever added, GHCR makes it private: open it under
your profile → Packages → Package settings, and set its visibility to public.

## Checking a release

```bash
sha256sum -c SHA256SUMS --ignore-missing
cosign verify-blob SHA256SUMS --bundle SHA256SUMS.sigstore.json \
  --certificate-identity-regexp '^https://github.com/rishabh30Gupta/leanpdf/\.github/workflows/sign-release\.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify leanpdf-0.1.1-x86_64-unknown-linux-musl.tar.gz --owner rishabh30Gupta
gh attestation verify oci://ghcr.io/rishabh30gupta/leanpdf-server:0.1.1 --owner rishabh30Gupta
```
