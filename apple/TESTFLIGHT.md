# TestFlight uploads

This is an owner-approved upload, not a release. It does not create groups,
assign builds, submit for review, invite testers, create links, change the
workspace version or run on pushes or pull requests.
**Internal Only still allows other internal testers.** Stop if anyone else can
receive the build, or any item below is unresolved.

Choose the audience **before** uploading. Both use the same private archive
and protected `ios-internal` environment (who can sign, not who can test).
Only the [Xcode upload option](https://developer.apple.com/documentation/xcode/distributing-your-app-for-beta-testing-and-releases)
`testFlightInternalTestingOnly` changes:

| Choice | Flag | Exact owner approval comment |
| --- | --- | --- |
| `internal-only` (default) | true | `internal-only SHA VERSION BUILD` |
| `external-eligible` | false | `external-eligible SHA VERSION BUILD` |

An internal build **cannot be promoted**. For external testing, explicitly
choose `external-eligible` for a fresh build. This regular App Store Connect
upload also permits later App Store submission. It does not publish the app.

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
Connect. Use Actions → **TestFlight upload** → Run workflow on `main`
as the owner. Select the audience and enter the reviewed full SHA, iOS version and build number.
These inputs and the approval comment are public; never put credentials there.

Check the pending deployment's workflow, audience, commit, version and build. Approve
only that deployment, with the exact audience-specific comment
printed by preflight. Reject anything unexpected. A rerun is not a new approval.

The disposable Mac compiles the [private Rust library](README.md#private-testflight-rust-build)
before receiving Apple secrets. It checks the
owner review, uses a temporary keychain and exact manual profiles, and verifies
the signed archive before a single `xcodebuild -exportArchive` upload. Only
that manual export gets `-allowProvisioningUpdates` for portal access (manual
signing may download profiles; no automatic signing or device registration).
No shared caches, raw signing logs or archive artifacts are published.
Use the last stage marker and fixed failure category for triage. Before
“Uploading to App Store Connect” the upload command has not run. From that
marker onward, a failure does not rule out receipt by Apple.
On failure, check Apple’s build list before another dispatch. Never change
audience as a fallback.

## After processing (separate owner actions)

Check the exact build, intended audience and compliance status. Stop on any
mismatch. Verify launch and Quick calculation on the owner's device first.

- **Internal only:** require the **Internal** (`INTERNAL_ONLY`) mark. Manually
  assign only to an internal group containing **Avinash alone**. Stop there.
- **External eligible:** require a regular build, not **Internal**. Keep it
  owner-only until separately authorized. Before external review, check
  [App Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)
  including public distribution intent (§2.2) and an accessible in-app and
  metadata privacy policy (§5.1.1). Complete Test Information and review
  contacts. Create an internal group first, then an empty external group.
  Adding a build can start Beta App Review. Supply What to Test, leave
  automatic notifications off and wait for approval. Only then, with owner
  permission, [invite by email or enable a public link](https://developer.apple.com/help/app-store-connect/test-a-beta-version/invite-external-testers/).
  A public link can be forwarded. Neither route requires giving testers
  access to App Store Connect.

## Safe checks

Run `python3 apple/testflight_test.py` anywhere. On the CI Xcode version,
`python3 -I apple/testflight.py dry-run` inspects the installed export help
and both targets’ resolved settings with synthetic IDs, and checks both
export plists without invoking export. Neither command signs
or uploads. The [unsigned private archive check](README.md#private-testflight-rust-build) verifies
the real iPhoneOS products separately; it does not prove Apple acceptance.
On a disposable Mac, `python3 apple/signing_identity_test.py` checks keychain
lookup with a generated identity, an ad hoc executable’s signature and
entitlements, and leaf extraction from a signed system tool. The test never
trusts the generated certificate.
