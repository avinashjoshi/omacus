# Direct Mac downloads

`MAC_MODE: developer-id` in `.github/workflows/release.yml` requires owner
approval for new releases. Existing downloads don't change. The direct app stays `dev.omacus.Omacus`;
no App Store record, provisioning profiles, new bundle ID or iOS secrets are needed.

## Owner setup

1. As Account Holder, use a fresh private key and CSR on a trusted Mac for a
   [Developer ID Application certificate](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)
   (not Installer or Apple Distribution). Install the certificate and export
   just that identity with its private key as a password-protected `.p12`.
   The disposable keychain includes Apple's public
   [Developer ID G2 intermediate](https://www.apple.com/certificateauthority/DeveloperIDG2CA.cer)
   even for a leaf-only export. The repository copy is PEM-encoded; compare
   its DER SHA-256 with `G2_SHA256` in `sign_mac.py` when rotating it.
   The intermediate is not a trust anchor. macOS must validate the identity.
   Back up the key and password privately.
2. In App Store Connect → Users and Access → Integrations, create a **separate
   team API key** for notarization on the same team (Developer role). Team
   keys have team-wide app access, not a single-app restriction. Download the
   `.p8` once and store it privately with the key ID and issuer UUID.
3. Create the GitHub environment `mac-direct` in this repository. Select only
   the branch `main`, no tags. Require only the repository owner as reviewer,
   allow self-review for owner releases and disable administrator bypass.
   Set these **environment secrets only**, never repository or organization
   secrets. Keep values out of commits, chat, command output and logs.

   | Name | Value |
   | --- | --- |
   | `MAC_TEAM` | Ten-character Apple Developer Team ID |
   | `MAC_P12` | Single-line base64 of the `.p12` file |
   | `MAC_PASSWORD` | Its export password |
   | `MAC_KEY` | Single-line base64 of the `.p8` file |
   | `MAC_KEY_ID` | API key ID |
   | `MAC_ISSUER` | Team key issuer UUID |

## Notarize main without publishing a release

1. As repository owner, go to **Actions → Release → Run workflow**. Choose
   **main** and action **notarize** (not `prepare` or `build`). Ignore the bump.
   This builds the current main SHA, **not** the previous tag's binaries.
   It runs CI and packaging, but never tags, publishes, signs an updater
   manifest, replaces downloads or deploys anything.
2. Check the run's SHA, workflow and environment rules. Wait for CI and both
   Mac builds. In **check → Check mac-direct protection before requesting
   approval**, copy `mac-notarize <full commit SHA>` with the actual 40 digits
   shown. In **Review deployments**, select only **mac-direct**, paste that
   exact comment and approve. This authorizes signing and two submissions to
   Apple. **Do not approve** a `mac-direct <SHA>` prompt for this task.
3. Require a green **sign-mac** and skipped **publish** and deploy jobs.
   On the run summary, download **Artifacts → notarized-mac**, not the
   `release-macos-*` build inputs. Unzip to get `omacus-macos-arm64.dmg`
   and `omacus-macos-x86_64.dmg`. Workflow artifacts in this public repo
   are downloadable by signed-in readers until they expire; they aren't private.
4. On a Mac, in the extracted folder, check both images:

   ```sh
   for image in omacus-macos-*.dmg; do
     codesign --verify --strict --verbose=2 "$image" &&
     xcrun stapler validate "$image" &&
     spctl --assess --type open --context context:primary-signature -vv "$image" || exit 1
   done
   ```

   Mount the matching image and check `codesign -dv --verbose=4 /Volumes/Omacus/Omacus.app`
   for the expected Developer ID Application and TeamIdentifier, then
   `spctl --assess --type execute -vv /Volumes/Omacus/Omacus.app` for acceptance.
   Use the actual mount path if it differs. Don't override a failed assessment.

## Publish a new version

Keep the existing first-open instructions until signed downloads are live.
At the first signed release, verify both public downloads, then limit
Open Anyway instructions to legacy versions in README.md, site/docs/index.html
(including FAQ metadata) and site/tools/gen.py. Regenerate the download page
and site/llms-full.txt and check tests/check_site_pages.py. The release notes
already select the installation instructions by signing mode.
Do not rerun older workflows to publish. A new version on main now rebuilds
from the merged commit instead of reusing branch candidates. Both native
builds and CI must pass. Pushes and `build` for tagged versions don't request
signing. An approval delay or Mac failure holds back the whole new release,
including Linux, Windows, the web app, site release deploy and sync worker.

Review the Release run, its workflow and the **built** commit (for `prepare`,
the merged SHA, not the dispatch SHA). Verify the environment rules above.
Approve only `mac-direct` with the exact comment `mac-direct <full commit SHA>`
shown in the check job. This authorizes both Apple submissions **and automatic
publication**. The release queue waits for approval. There is no preview pause
after notarization. Signing requires the first attempt of a run so an earlier
approval cannot be reused. After investigating a signing failure, start a
fresh dispatch with the intended action rather than re-running jobs.

A fresh hosted Mac expands a writable copy of each minimum-size image so
`codesign` can rewrite the executable. It shrinks the volume again after
verifying the app and before compressing and signing the image.
It replaces the ad-hoc signatures with timestamped, hardened
Developer ID signatures, signs each DMG, submits the outer image to Apple,
requires `Accepted`, staples and validates the DMG, and assesses the image and
mounted app. The app isn't separately stapled. Only then does publish replace
both images before checksums, minisign, tagging, release and downstream deploys.
The original CI artifacts are not the published downloads.

On failure stop and inspect the failing stage. `codesign` errors report
only a fixed category, never command output. `security framework` alone
doesn't distinguish trust problems from private-key access problems.
For rejection use the submission
ID to retrieve `notarytool log` privately. A timeout need not cancel Apple's
processing. Check the submission history and existing tags before any retry;
don't switch to ad-hoc as a retry. Replacing credentials requires updating
the environment, not changing the updater key. Verify actual browser downloads
on clean Macs of both architectures with quarantine intact, including a fresh
launch and upgrade. CI tests disposable keychain setup and ad-hoc signature
replacement separately. It cannot establish Developer ID key access, trust,
timestamping or Apple acceptance.
