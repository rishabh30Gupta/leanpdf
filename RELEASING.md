# Releasing

Releases are built by the [Release workflow](.github/workflows/release.yml) when a version tag is pushed.
Nobody builds or uploads anything by hand.

## Making a release

1. In a pull request, set the new version in `Cargo.toml` under `[workspace.package]`. The library, the CLI,
   the server and the Python package all take their version from there. Run `cargo check` so `Cargo.lock`
   picks it up, then merge.
2. Tag the merge commit and push the tag:

   ```bash
   git switch main && git pull
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The workflow first checks that the tag matches `Cargo.toml`, and stops if it doesn't. Then it builds:
   - `leanpdf` and `leanpdf-server` binaries for Linux x86_64 and arm64 (static), macOS arm64 and Windows x86_64
   - Python wheels for the same platforms, plus the source distribution
   - `SHA256SUMS`, with signed build provenance for every file
   - a GitHub release, with notes generated from the merged pull requests and grouped by label (see
     [.github/release.yml](.github/release.yml))
   - the container image `ghcr.io/rishabh30gupta/leanpdf-server`, tagged `0.2.0`, `0.2` and `latest`, signed
     with cosign

To try a release without publishing anything, run the workflow by hand: Actions → Release → Run workflow.
It builds every file and lists them, but publishes nothing.

## PyPI and crates.io

Both use trusted publishing: the registry trusts this repository's release workflow through GitHub's OIDC
identity, so no API token is stored anywhere. Both are off until they are set up.

**PyPI**
1. On pypi.org, under Publishing, add a pending trusted publisher: project `leanpdf`, owner `rishabh30Gupta`,
   repository `leanpdf`, workflow `release.yml`, environment `pypi`.
2. In the repository, create the environment `pypi` (Settings → Environments).
3. Set the repository variable `PUBLISH_PYPI` to `true` (Settings → Secrets and variables → Actions →
   Variables).

**crates.io**
1. Publish the first version by hand with `cargo publish -p leanpdf`, since crates.io can only add a trusted
   publisher to a crate that already exists. Then, in the crate's settings on crates.io, add a trusted
   publisher: repository `rishabh30Gupta/leanpdf`, workflow `release.yml`, environment `crates-io`.
2. Create the environment `crates-io` in the repository.
3. Set the repository variable `PUBLISH_CRATES` to `true`.

## The container image on GHCR

GHCR makes a new package private. After the first image is pushed, open the package (your profile →
Packages → leanpdf-server → Package settings), set its visibility to public, and link it to this repository.

## Checking a release

```bash
sha256sum -c SHA256SUMS --ignore-missing
gh attestation verify leanpdf-0.2.0-x86_64-unknown-linux-musl.tar.gz --owner rishabh30Gupta
gh attestation verify oci://ghcr.io/rishabh30gupta/leanpdf-server:0.2.0 --owner rishabh30Gupta
```
