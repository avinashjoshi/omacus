# TestFlight Internal Only

This is a one-owner upload, not a release. It does not create Apple resources,
invite testers, change the workspace version or run on pushes or pull requests.
**Internal Only still allows other internal testers.** Stop if anyone else can
receive the build, or any item below is unresolved.

## Owner setup, separate from this change

1. Confirm active membership, agreements and the intended team. Register the
   permanent explicit iOS app ID and the same ID plus `.QuickWidget`. No App
   Group. Create one restricted iOS app record for the app. Review app access,
   default groups and testers. Disable automatic distribution everywhere for
   this app. Only Avinash should have access to the build.
2. On a trusted computer prepare one password-protected Apple Distribution
   PKCS#12 with its private key and two current App Store Connect profiles
   using that same certificate, one per identifier. Use a dedicated **Developer**
   [team API key](https://developer.apple.com/documentation/appstoreconnectapi/creating-api-keys-for-app-store-connect-api)
   for upload. Team keys span all apps; do not proceed if that scope is not
   acceptable. No Admin key, Apple login, 2FA code or GitHub PAT.
3. Before dispatch, create the **ios-internal** GitHub environment. Select
   only branch `main`, no tags. Require the repository owner as the **sole**
   reviewer, allow self-review (the owner dispatches), and disable admin bypass.
   Never put credentials at repository or organization scope. In this
   environment only, set:

   | Environment secrets | Value |
   | --- | --- |
   | `TF_TEAM`, `TF_APP_ID` | Team ID and app bundle ID, not the numeric store ID |
   | `TF_APP_PROFILE`, `TF_WIDGET_PROFILE` | Corresponding `.mobileprovision` files, each single-line base64 |
   | `TF_P12`, `TF_PASSWORD` | PKCS#12 as single-line base64 and its separate password |
   | `TF_KEY`, `TF_KEY_ID`, `TF_ISSUER` | `.p8` as single-line base64, key ID and issuer UUID |

   Keep values off the checkout and out of chat, logs and screenshots. Leave
   runner and step debugging off. Review every workflow that can use this
   environment. Remove temporary secrets and retire the dedicated key after use.

## One reviewed build

Review the full current `main` commit, including workflows, build scripts and
dependencies. Require green unsigned archive checks. Resolve required-reason
APIs, privacy manifests and export compliance with the owner **before approval**.
Sync uses Rust cryptography in addition to Apple frameworks; no exemption is
assumed. Confirm both IDs and a fresh, increasing build number in App Store
Connect. Use Actions → **TestFlight Internal Only** → Run workflow on `main`
as the owner. Enter the reviewed full SHA, iOS version and build number.
These inputs and the approval comment are public; never put credentials there.

Check the pending deployment's workflow, commit, version and build. Approve
only that deployment, with the exact `internal-only SHA VERSION BUILD` comment
printed by preflight. Reject anything unexpected. A rerun is not a new approval.

The disposable Mac compiles the [private Rust library](README.md#private-testflight-rust-build)
before receiving Apple secrets. It checks the
owner review, uses a temporary keychain and exact manual profiles, and verifies
the signed archive before a single `xcodebuild -exportArchive` upload. Only
that manual export gets `-allowProvisioningUpdates` for portal access (manual
signing may download profiles; no automatic signing or device registration).
No shared caches, raw signing logs or archive artifacts are published.
On failure, check Apple’s build list before another dispatch. Never fall back
to an ordinary upload.

Wait for the exact processed build marked **Internal** (`INTERNAL_ONLY`).
The owner must settle any Apple compliance questions. Manually assign only
that build to an internal group containing **Avinash alone**. Verify installation,
launch and Quick calculation on his phone. No public link, external testing
or App Review.

## Safe checks

Run `python3 apple/testflight_test.py` anywhere. On the CI Xcode version,
`python3 -I apple/testflight.py dry-run` inspects the installed export help
and both targets’ resolved settings with synthetic IDs. Neither command signs
or uploads. The [unsigned private archive check](README.md#private-testflight-rust-build) verifies
the real iPhoneOS products separately; it does not prove Apple acceptance.
