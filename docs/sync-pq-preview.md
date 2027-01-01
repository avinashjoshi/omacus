# Sync migration rehearsal

`sync-pq-preview` is off by default. Do not enable it in packages or deployments. It has no account lookup, enrollment, key export to storage, protocol switch or network route. The example talks over stdin/stdout, uses fresh in-memory identities and wraps only a synthetic notebook key. The two processes exchange public keys directly. This is not a trust bootstrap for a real account.

`ml-dsa` implements [ML-DSA-65](https://csrc.nist.gov/pubs/fips/204/final). `hpke` 0.15.3 uses RustCrypto [ML-KEM-768](https://csrc.nist.gov/pubs/fips/203/final) with SHAKE256 and AES-256-GCM here, **only for the wrap**. The library documents [draft-ietf-hpke-pq-04](https://www.ietf.org/archive/id/draft-ietf-hpke-pq-04.html); [check the current draft](https://datatracker.ietf.org/doc/draft-ietf-hpke-pq/) before even comparing implementations. FIPS publication of the primitives does not validate a library or standardize this HPKE profile. Neither RustCrypto implementation claims an independent audit. This code is for testing, not a choice of production provider.

The test compares the engine's request bytes with the Worker encoder and checks that the Rust relay rejects the new signature length. It does not send the signature in a real request. HPKE base mode does not establish who sent a wrap. The sample checks the pinned sender's signature over the request before opening it. No production parser retries a different algorithm.

## Reproduce

Use the repository's `wasm-bindgen` CLI version and Node 24.24 or another Node with ML-DSA-65 WebCrypto support. From the repo root with the default Cargo target directory:

```sh
cargo test --locked -p omacus-engine --lib --features sync-pq-preview sync_keys::preview
cargo test --locked -p omacus --features sync-pq-preview --test sync_pq
cargo build --locked -p omacus-sync-web --features sync-pq-preview --example sync-pq-peer
out=$(mktemp -d)
cargo build --target-dir "$out" --locked -p omacus-sync-web --features sync-pq-preview --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir "$out/pkg" "$out/wasm32-unknown-unknown/release/omacus_sync_web.wasm"
node tests/sync-pq-preview.mjs target/debug/examples/sync-pq-peer "$out/pkg/omacus_sync_web.js"
cargo check --locked -p omacus-mobile --features omacus-sync-web/sync-pq-preview --target aarch64-linux-android --target aarch64-apple-ios
```

Pass a previous build's `omacus_sync_web.js` as a third argument to the Node script to also test checkpoint import, device approval and recovery in both directions on the unchanged protocol. Keep its matching WASM binary alongside it.

The native tests exercise recovery, an interrupted in-memory rewrap, stale generations, legacy device and signature sizes, and restoration of a manifest with its sealed objects. The Node test exchanges signed samples both ways, also verifying them independently with Node WebCrypto. It does not establish Cloudflare runtime support. Target checks do not run a phone app.

## Offline record budget

`tests/sync_pq/records.rs` is compiled only into the feature-gated integration test. Its `OMACUS-TEST/1` marker is not a Sync version. A separately supplied identity verifies the exact fixture bytes, including the signer ID. The list entries, inner signatures, wraps and page are padding, not evidence of authority or decryptability. Signed legacy records go through the existing readers separately.

The fixture borrows slices within a 1 MiB record and a **test-only** 256 KiB history budget, with at most 64 snapshots and 64 members per snapshot. Using today's framing with wider fields costs 18 bytes plus 3,367 bytes per snapshot and 3,152 per member in each snapshot. Including the recovery row, four devices need 64,133 bytes and five need 86,412. Even two devices after joins and removals (successive row counts 1, 2, 3, 2, 3, 2, 3) need 74,019. Local storage and relay approval stop at 65,536. A projected device wrap including the recovery receive key needs 2,336 bytes, independently over the approval limit.

Raising the history limit only delays exhaustion. A production version needs a reviewed way to bound authenticated history while preserving continuity, recovery and rollback checks. Budget stored records, approvals, encoded requests and backups separately. The fixture does not choose a history representation or change any limits.

## Offline page transfer

`tests/sync_pq/pages.rs` signs each synthetic snapshot separately with one preview identity. The test supplies the key and every expected byte independently of delivery. These pins stand in for a missing authenticated history reference, not a way to discover one. Member rows are padding. The receiver compares the retained prefix and stages only missing snapshots. It appends nothing until the exact suffix verifies and the stream ends.

| Fixture | Pages / full signature checks | Largest page (bytes) | Total signed bytes | Base64 bytes |
| --- | ---: | ---: | ---: | ---: |
| Five devices and recovery | 6 | 22,279 | 86,394 | 115,200 |
| Rows 1, 2, 3 then 30 remove/add pairs | 63 | 12,823 | 703,833 | 938,568 |
| 64 rows on every page (size ceiling only) | 64 | 205,095 | 13,126,080 | 17,501,440 |

Totals omit the inline fixture's 18-byte header, any legacy prefix and transport framing. A single input is capped at 273,460 base64 bytes before decoding. One missing final page costs one signature check, but comparing the pinned prefix still takes linear work. Paging bounds each transfer, not total storage or recovery cost. This in-memory test does not model network buffering, crash-safe persistence or verification of real membership changes.

## Before changing the protocol

1. Require a reviewed profile, provider and independent vectors for every target, including a verifier-only implementation for both relays. Never ship the client opener to a relay. Verify entropy failure handling, stack use and CPU budgets on target.
2. Introduce a separate, bounded version with a signed suite and generation, without changing legacy limits. A single encapsulation is 1,088 bytes before ciphertext, already larger than today's 1,024-byte approval wrap limit. Device entries would grow from 80 to 3,152 bytes and signatures from 64 to 3,309 bytes. Repeating full snapshots for six successive additions starting from empty would take **86,046 bytes** just for keys, IDs and signatures, over the 64 KiB chain limit. Require bounded history and replay/fork tests, not just larger constants.
3. Deploy both relay readers first with writes disabled. Keep existing signed requests, chain checks, nonce and revision rules intact. Ship independent readers and crash-safe local staging everywhere. Keep the existing account locator separate from new recovery authority. Authenticate complete keys in pairing, invitations and recovery. Never infer support from a missing field or an unauthenticated relay response.
4. Before activation, verify every member and recovery path, restore an encrypted backup, and reconcile pending edits and joins. An old or missing device blocks activation until upgraded or explicitly removed by its owner. Never silently evict it. Drop staged state on conflict; old records stay authoritative. No dual wraps as a migration endpoint.
5. Only with separate approval, rotate secrets, reseal data and atomically publish a verified new generation with a monotonic client and relay floor. Rehearse retries, rollback and disaster recovery first. After commit, rollback needs a compatible reader; never restore legacy authorization or roll the floor back. Old encrypted copies are not retroactively upgraded.
