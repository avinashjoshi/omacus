#![cfg(feature = "sync-pq-preview")]

#[path = "sync_pq/records.rs"]
mod records;

use omacus_engine::sync_keys::{auth_message, preview};
use omacus_relay::auth::read_auth;
use omacus_sync_web::desk::hex;
use std::collections::BTreeMap;

#[test]
fn legacy_relay_will_not_parse_a_preview_signature() {
    let peer = preview::Identity::generate().unwrap();
    let message = auth_message("PUT", "/v1/preview", 42, &[5; 16], b"{}");
    let signature = peer.sign(&message).unwrap();
    let mut headers = BTreeMap::from([
        ("x-omacus-device".into(), hex(&[3; 16])),
        ("x-omacus-time".into(), "42".into()),
        ("x-omacus-nonce".into(), hex(&[5; 16])),
        ("x-omacus-signature".into(), hex(&signature)),
    ]);
    assert!(read_auth(&headers).is_none());
    headers.insert("x-omacus-signature".into(), hex(&[0; 64]));
    assert!(read_auth(&headers).is_some());
}
