# Direct Mac downloads

`MAC_MODE: adhoc` in `.github/workflows/release.yml` keeps today's releases.
Adding secrets alone does nothing. The direct app stays `dev.omacus.Omacus`;
no App Store record, provisioning profiles, new bundle ID or iOS secrets are needed.

## Owner setup, before enabling

1. As Account Holder, use a fresh private key and CSR on a trusted Mac for a
   [Developer ID Application certificate](https://developer.apple.com/help/account/certificates/create-developer-id-certificates/)
   (not Installer or Apple Distribution). Install the certificate and export
   just that identity with its private key as a password-protected `.p12`.
   Include the matching Apple Developer ID intermediate if needed for trust.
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

## Activation and release

In a separate reviewed change, set `MAC_MODE: developer-id` and coordinate
the README, help and download page instructions with the first signed release.
Do not rerun older workflows to publish. A new version on main now rebuilds
from the merged commit instead of reusing branch candidates. Both native
builds and CI must pass. Already-tagged versions don't request signing.

Review the Release run, its workflow and the **built** commit (for `prepare`,
the merged SHA, not the dispatch SHA). Verify the environment rules above.
Approve only `mac-direct` with the exact comment `mac-direct <full commit SHA>`
shown in the check job. This authorizes both Apple submissions **and automatic
publication**. The release queue waits for approval. There is no preview pause
after notarization.

A fresh hosted Mac replaces the ad-hoc signatures with timestamped, hardened
Developer ID signatures, signs each DMG, submits the outer image to Apple,
requires `Accepted`, staples and validates the DMG, and assesses the image and
mounted app. The app isn't separately stapled. Only then does publish replace
both images before checksums, minisign, tagging, release and downstream deploys.
The original CI artifacts are not the published downloads.

On failure stop and inspect the failing stage. For rejection use the submission
ID to retrieve `notarytool log` privately. A timeout need not cancel Apple's
processing. Check the submission history and existing tags before any retry;
don't switch to ad-hoc as a retry. Replacing credentials requires updating
the environment, not changing the updater key. Verify actual browser downloads
on clean Macs of both architectures with quarantine intact, including a fresh
launch and upgrade. CI's unsigned fixture does not prove Apple acceptance.
