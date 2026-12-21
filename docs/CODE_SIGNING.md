# Code Signing Policy

Status: **In progress** — the pipeline is in place (`.github/workflows/release.yml`,
job `sign-windows`); signing activates when the repository's SignPath
variables are configured. Until then, Windows releases ship unsigned and
SmartScreen shows its standard "unknown publisher" warning (workaround:
**More info → Run**, see `README.md`).

## Attestation

Windows release artifacts of gcalendar are signed with
[SignPath](https://signpath.io) (SignPath.io / SignPath Foundation, the
open-source code signing path).

## Why SignPath (OSS path)

- gcalendar is an OSI-licensed (MIT), publicly maintained project with a
  public repository, release pages, and documentation — the criteria the
  SignPath Foundation requires for the free OSS signing path.
- No proprietary components, no commercial dual-licensing: the entire
  repository ships under the single MIT `LICENSE`; every dependency in
  `Cargo.lock` is a well-known open-source crate (MIT / Apache-2.0).
- The signing key is hosted by SignPath, not embedded in the repository:
  the workflow talks to SignPath with an API token (a GitHub secret), and
  the key material never touches a runner or this repository.
- RFC 3161 timestamps are applied by SignPath at signing time, so signed
  artifacts stay verifiable long after the signing certificate's validity
  window.

## Eligibility self-assessment (for the SignPath application)

| Requirement | State |
| --- | --- |
| OSI license on all code, no dual-licensing | MIT, single `LICENSE` |
| No proprietary components | All 497 locked dependencies are OSS (MIT/Apache) |
| Actively maintained, already released, documented | v0.3.x releases, `README.md`, `docs/`, `CHANGELOG.md` |
| Public repo + releases/downloads page + description | `github.com/shevchukdp/gcalendar` |
| Code signing policy page with the SignPath statement | this document, linked from `README.md` |
| Team roles | See "Roles" below |
| MFA | MFA on the GitHub account (repository, tokens, release approval) and on the SignPath user account |
| Privacy / uninstall | See "Key and token handling" below |
| Manual confirmation of each release | See "Manual release confirmation" below |

The application is a **manual review** at SignPath; rejection (for example,
not enough public signals yet) is not final, but also not guaranteed.

## Roles

| Role | Who | Responsibility |
| --- | --- | --- |
| Repository & release owner | `shevchukdp` (sole maintainer) | Approves release builds, creates the `release` environment approval, cuts tags |
| SignPath project admin | the same account | Organization/project/signing policy management, user access, key revocation |
| CI executor | GitHub Actions (GitHub-hosted runners only) | Builds, stages, and submits artifacts; never holds key material |

A single-maintainer project: MFA on the GitHub account is the access
control boundary, and every release publish goes through the required
reviewer of the `release` environment (below).

## Manual release confirmation

The `publish-release` job in `.github/workflows/release.yml` runs in the
GitHub environment **`release`** with a required reviewer. Tag-push and
manual dispatch releases therefore pause until the maintainer approves the
publish in the Actions UI — the agent or a push never publishes a release
unattended. Signing (the `sign-windows` job) happens automatically for a
submitted artifact; publishing a signed (or unsigned, pre-activation)
release is the human-confirmed step.

## Key and token handling

- No private key in the repository or in runner images: signing is
  delegated to SignPath via the `SIGNPATH_API_TOKEN` GitHub **secret**
  (API token, not a key — it can be revoked and re-issued from the
  SignPath UI at any time).
- The configuration variables `SIGNPATH_ORGANIZATION_ID`,
  `SIGNPATH_PROJECT_SLUG`, and `SIGNPATH_SIGNING_POLICY_SLUG` are plain
  GitHub **variables** (public identifiers, not credentials).
- Uninstall path: remove the SignPath GitHub App, delete the repository
  secret, and revoke the SignPath user — the workflow degrades to
  unsigned releases (the `sign-windows` job detects the missing variables
  and skips the signing step), nothing breaks.

## SmartScreen note

An Authenticode signature removes the "unknown publisher" warning, but
SmartScreen still accumulates **reputation** for a new certificate — the
first sign-ins may show a softer warning until download counts build up.
"Zero warnings from the very first launch" is not promised.

## Artifacts that get signed

All shipped PE binaries inside the Windows release zip (currently
`gcalendar.exe`; the zip also carries `README.md` and `LICENSE`, which are
not signed). Future installers (`installer.iss` / MSI / MSIX) must be
added to the SignPath artifact configuration and signed the same way —
sign every shipped `exe`/`dll`/`msi`/`msix`, not just the installer.
Files are never modified after signing; `SHA256SUMS.txt` is computed
over the final (signed) zip.
