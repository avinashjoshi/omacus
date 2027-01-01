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
a peer. A failed fill at either entropy boundary must return no signature.

The two direct OS random fills are for disposable test keys only. The
[libcrux README](https://docs.rs/crate/libcrux-ml-dsa/0.0.13/source/README.md)
recommends a DRBG rather than direct OS randomness. This test neither defines
a production entropy policy nor guarantees erasure of keys or intermediates.
