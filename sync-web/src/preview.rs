//! An ephemeral peer for the offline interoperability test. Never reads a Desk.

use crate::desk::{b64_decode, b64_encode};
use omacus_engine::sync_keys::{
    SyncKeyError, VaultKey, auth_message, open_page, preview, seal_page,
};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

const RECIPIENT: [u8; 16] = [3; 16];

fn request(body: &str) -> Vec<u8> {
    auth_message("PUT", "/v1/preview", 42, &[5; 16], body.as_bytes())
}

#[wasm_bindgen]
pub struct PreviewPeer(preview::Identity);

#[wasm_bindgen]
impl PreviewPeer {
    pub fn request_bytes(body: &str, nonce: &[u8]) -> Option<Vec<u8>> {
        Some(auth_message(
            "PUT",
            "/v1/preview",
            42,
            nonce.try_into().ok()?,
            body.as_bytes(),
        ))
    }

    pub fn generate() -> Option<Self> {
        preview::Identity::generate().ok().map(Self)
    }

    pub fn receive_key(&self) -> Vec<u8> {
        self.0.receive_key()
    }

    pub fn verify_key(&self) -> Vec<u8> {
        self.0.verify_key()
    }

    pub fn sample(&self, recipient: &[u8]) -> Option<String> {
        let vault = VaultKey::generate().ok()?;
        let page = seal_page(&vault, 1, b"garden", b"12 tulips").ok()?;
        let wrap = preview::wrap(recipient, &vault, 1, &RECIPIENT).ok()?;
        let body = json!({
            "id": b64_encode(vault.id()),
            "enc": b64_encode(&wrap.encapsulation),
            "ciphertext": b64_encode(&wrap.ciphertext),
            "page": b64_encode(&page),
        })
        .to_string();
        let signature = self.0.sign(&request(&body)).ok()?;
        Some(json!({"body":body,"signature":b64_encode(&signature)}).to_string())
    }

    pub fn accepts(&self, pinned: &[u8], body: &str, signature: &[u8]) -> bool {
        preview::verify(pinned, &request(body), signature)
            && self
                .read_sample(body)
                .is_ok_and(|plain| plain == b"12 tulips")
    }
}

impl PreviewPeer {
    fn read_sample(&self, body: &str) -> Result<Vec<u8>, SyncKeyError> {
        let data: Value = serde_json::from_str(body).map_err(|_| SyncKeyError::Corrupt)?;
        let field = |name: &str| b64_decode(data[name].as_str().ok_or(SyncKeyError::Corrupt)?);
        let id = field("id")?.try_into().map_err(|_| SyncKeyError::Corrupt)?;
        let wrap = preview::Wrap {
            encapsulation: field("enc")?,
            ciphertext: field("ciphertext")?,
        };
        let vault = self.0.open(&wrap, id, 1, &RECIPIENT)?;
        open_page(&vault, 1, b"garden", &field("page")?)
    }
}
