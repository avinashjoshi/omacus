# Offline mobile signature test

This standalone Cargo workspace is not a dependency of Omacus. Run
`cargo test --locked --release --manifest-path tests/mobile-signatures/Cargo.toml`
on the host. The Apple phone simulator build links the static library into
Debug NotebookTests only. Android's test build links a separate JNI library
into the x86_64 instrumentation APK. The mobile PR workflows run each test and
check the ordinary APK and unsigned device archive for fixture bytes.

`vectors.json` contains public inputs only, encoded in standard base64:
[NIST ACVP ML-DSA-65 sigVer group 3](https://github.com/usnistgov/ACVP-Server/tree/3adf0837732eab0f801b387692b2db2166687208/gen-val/json-files/ML-DSA-sigVer-FIPS204)
cases 32 and 33, and five synthetic RustCrypto 0.1.3 signatures over preview
request, list and record messages from Omacus 128d9f5. The test also signs
each preview message with portable libcrux, with and without context, and
checks the result with both providers. It never reads a notebook or contacts
a peer. There is no persistent state. The test entry point returns only
pass/fail.

Each disposable key and signature uses a fresh [libcrux HMAC-DRBG](https://docs.rs/libcrux-hmac-drbg/0.0.4/libcrux_hmac_drbg/)
seeded by fallible `SysRng`, with separate 32-byte requests for key generation
and signing. The test fails the entropy and nonce reads individually, injects
an instantiation error and a generation error at each request, and passes an
oversized signing context. Each failure must return neither public key nor
signature. Injected provider errors test handling, not provider internals.

`generate_key_pair_mut` writes into a fixed, preallocated `Zeroizing` private
buffer; `sign_mut` borrows it. Normal drop clears that allocation and the
caller’s randomness buffer, including on early returns. This does not cover
by-value arguments, provider state, temporary or compiler copies, or aborts.
It does not establish production entropy policy or secure storage.
