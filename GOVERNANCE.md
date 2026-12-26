# Governance

leanpdf is a small project with one maintainer. This page says how decisions are made, who does what, and how the
project would carry on if the maintainer stopped.

## How decisions are made

The project uses a **maintainer-led** model:

- **Day-to-day changes** (bug fixes, features, documentation) are proposed as pull requests. A pull request is
  merged when it meets [CONTRIBUTING.md](CONTRIBUTING.md) and every required check passes. The maintainer
  reviews and merges pull requests from contributors.
- **Larger changes** (a new public API, a change to the security model, dropping a platform, or anything on the
  roadmap's "not planned" list) start as a GitHub issue so anyone can comment before work begins. The maintainer
  makes the final call and records the reason in the issue.
- **Security fixes** follow the private process in [SECURITY.md](SECURITY.md).
- **Automated changes:** dependency updates from Dependabot and the release pull requests from release-please
  merge themselves once every required check passes; a `hold` label stops that for any one pull request.

When the project has more than one maintainer, decisions that maintainers disagree on are settled by discussion
in the issue, and, failing that, by a majority of maintainers.

## Roles and responsibilities

| Role | Who | Responsibilities |
|---|---|---|
| Maintainer | [rishabh30Gupta](https://github.com/rishabh30Gupta) | Reviews and merges pull requests; triages issues; handles vulnerability reports; keeps the roadmap, documentation and release pipeline working; owns the repository, PyPI project and release signing setup |
| Contributor | anyone who opens an issue or pull request | Follows CONTRIBUTING.md and the code of conduct; adds tests with changes |
| Security reporter | anyone | Reports vulnerabilities privately as SECURITY.md describes |
| Release automation | the `leanpdf-release` GitHub App, release-please and the release workflow | Opens release pull requests, tags releases, builds, signs and publishes them; holds no long-lived secrets beyond the app's own key |
| Dependency automation | Dependabot | Opens pull requests for dependency and base-image updates |

The maintainer list is also in the repository's settings (collaborators with admin access). New maintainers are
invited by the existing maintainers after a record of good contributions, and are added to the table above.

## Continuity

The project must be able to keep going within a week if the maintainer can no longer look after it. To make that
possible, the maintainer keeps the recovery information for every account the project depends on in a secure
store that a person they trust can open if the maintainer is unable to continue, with written instructions
and permission to take over the project. This covers:

- the GitHub account that owns the repository (and its recovery codes), so issues can be managed, pull requests
  merged and maintainers added;
- the PyPI account that owns the `leanpdf` project;
- the `leanpdf-release` GitHub App's settings (the app is owned by the same GitHub account).

No signing keys need to be handed over: releases are signed with Sigstore keyless signing, bound to this
repository's release workflow, so whoever controls the repository can release. The code is licensed MIT OR
Apache-2.0, so anyone may also continue it as a fork.
