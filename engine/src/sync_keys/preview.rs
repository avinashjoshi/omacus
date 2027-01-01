//! Offline migration rehearsal only. No wire format, persistence or suite negotiation.

use super::{SyncKeyError, VaultKey, bind, random_bytes};
use hpke::{
    Deserializable, Kem, OpModeR, OpModeS, Serializable, aead::AesGcm256, kdf::KdfShake256,
    kem::MlKem768, single_shot_open, single_shot_seal,
};
use ml_dsa::{KeyInit, Keypair, MlDsa65, Signature, Signer, SigningKey, Verifier, VerifyingKey};
use zeroize::Zeroizing;

pub struct Identity {
    signing: SigningKey<MlDsa65>,
    receiving: <MlKem768 as Kem>::PrivateKey,
}

pub struct Wrap {
    pub encapsulation: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Result<Self, SyncKeyError> {
        let seed = Zeroizing::new(random_bytes::<32>()?);
        let receiving = Zeroizing::new(random_bytes::<64>()?);
        Ok(Self {
            signing: SigningKey::new_from_slice(seed.as_slice())
                .map_err(|_| SyncKeyError::Unavailable)?,
            receiving: Deserializable::from_bytes(receiving.as_slice())
                .map_err(|_| SyncKeyError::Unavailable)?,
        })
    }

    pub fn verify_key(&self) -> Vec<u8> {
        self.signing.verifying_key().encode().to_vec()
    }

    pub fn receive_key(&self) -> Vec<u8> {
        MlKem768::sk_to_pk(&self.receiving).to_bytes().to_vec()
    }

    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, SyncKeyError> {
        self.signing
            .try_sign(message)
            .map(|s| s.encode().to_vec())
            .map_err(|_| SyncKeyError::Unavailable)
    }

    pub fn open(
        &self,
        wrap: &Wrap,
        id: [u8; 16],
        epoch: u64,
        recipient: &[u8; 16],
    ) -> Result<VaultKey, SyncKeyError> {
        let enc =
            Deserializable::from_bytes(&wrap.encapsulation).map_err(|_| SyncKeyError::Corrupt)?;
        let aad = bind(b"preview-vault-key", epoch, &id, Some(recipient));
        let plain = Zeroizing::new(
            single_shot_open::<AesGcm256, KdfShake256, MlKem768>(
                &OpModeR::Base,
                &self.receiving,
                &enc,
                &aad,
                &wrap.ciphertext,
                &aad,
            )
            .map_err(|_| SyncKeyError::Sealed)?,
        );
        Ok(VaultKey {
            id,
            key: plain
                .as_slice()
                .try_into()
                .map_err(|_| SyncKeyError::Corrupt)?,
        })
    }
}

pub fn verify(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = VerifyingKey::<MlDsa65>::new_from_slice(public) else {
        return false;
    };
    let Ok(signature) = Signature::try_from(signature) else {
        return false;
    };
    key.verify(message, &signature).is_ok()
}

pub fn wrap(
    public: &[u8],
    vault: &VaultKey,
    epoch: u64,
    recipient: &[u8; 16],
) -> Result<Wrap, SyncKeyError> {
    let key = Deserializable::from_bytes(public).map_err(|_| SyncKeyError::Corrupt)?;
    let aad = bind(b"preview-vault-key", epoch, vault.id(), Some(recipient));
    let (enc, ciphertext) = single_shot_seal::<AesGcm256, KdfShake256, MlKem768>(
        &OpModeS::Base,
        &key,
        &aad,
        vault.secret(),
        &aad,
    )
    .map_err(|_| SyncKeyError::Unavailable)?;
    Ok(Wrap {
        encapsulation: enc.to_bytes().to_vec(),
        ciphertext,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync_keys::*;
    use crate::sync_objects::{Incoming, MANIFEST_ID, assemble, plan};

    #[test]
    fn both_readers_can_restore_the_same_sealed_manifest_and_objects() {
        let vault = VaultKey::generate().unwrap();
        let set = PageSet {
            doc: Vec::new(),
            pages: vec![("garden".into(), "12 tulips".into())],
            meta: SyncMeta::default(),
        };
        let saved = plan(&vault, 2, &set, &[], 7).unwrap();
        let objects: Vec<_> = saved
            .objects
            .into_iter()
            .map(|object| Incoming {
                id: object.id,
                revision: object.base + 1,
                body: object.body,
            })
            .collect();
        let peer = Identity::generate().unwrap();
        let staged = wrap(&peer.receive_key(), &vault, 2, &[3; 16]).unwrap();
        let next = peer.open(&staged, *vault.id(), 2, &[3; 16]).unwrap();
        for key in [vault, next] {
            let manifest =
                open_manifest_seal(&key, 2, MANIFEST_ID, &saved.sealed_manifest, 7).unwrap();
            let restored = assemble(&manifest, &objects, &[], &[]).unwrap();
            assert_eq!(
                PageSet::from_bytes(&restored.packed).unwrap().pages,
                set.pages
            );
            assert!(matches!(
                open_manifest_seal(&key, 2, MANIFEST_ID, &saved.sealed_manifest, 8),
                Err(SyncKeyError::Older)
            ));
        }
    }

    #[test]
    fn interrupted_rewrap_leaves_both_original_paths_readable() {
        let root = RecoveryKey::from_entropy([9; 16])
            .accept()
            .unwrap()
            .root("")
            .unwrap();
        let old = DeviceKeys::generate().unwrap();
        let vault = VaultKey::generate().unwrap();
        let recovery = recovery_public_key(&root).unwrap();
        let backup = wrap_vault_for_recovery(&recovery, &vault, 2).unwrap();
        let device = wrap_vault_for_device(&old.public(), &vault, 2, Some(&recovery)).unwrap();
        let page = seal_page(&vault, 2, b"garden", b"12 tulips").unwrap();
        let id = *vault.id();
        drop(vault);
        let recovered = open_recovery_wrap(&root, &backup, 2, &id).unwrap();
        let next = Identity::generate().unwrap();
        let recipient = old.public();
        assert!(wrap(recipient.receive_key(), &recovered, 2, recipient.id()).is_err());
        let mut staged = wrap(&next.receive_key(), &recovered, 2, recipient.id()).unwrap();
        assert_eq!(staged.encapsulation.len(), 1088);
        assert_eq!(staged.ciphertext.len(), 48);
        assert!(next.open(&staged, id, 3, recipient.id()).is_err());
        assert!(next.open(&staged, id, 2, &[7; 16]).is_err());
        assert!(
            Identity::generate()
                .unwrap()
                .open(&staged, id, 2, recipient.id())
                .is_err()
        );
        staged.ciphertext.pop();
        assert!(next.open(&staged, id, 2, recipient.id()).is_err());
        drop(staged);
        let original = open_device_wrap(&old, &device, 2, &id).unwrap();
        let retry = wrap(&next.receive_key(), &original, 2, recipient.id()).unwrap();
        let reopened = next.open(&retry, id, 2, recipient.id()).unwrap();
        for key in [
            original,
            reopened,
            open_recovery_wrap(&root, &backup, 2, &id).unwrap(),
        ] {
            assert_eq!(open_page(&key, 2, b"garden", &page).unwrap(), b"12 tulips");
        }
    }

    #[test]
    fn signatures_require_the_pinned_key_and_exact_request() {
        let device = Identity::generate().unwrap();
        let public = device.verify_key();
        let message = auth_message("GET", "/v1/test", 42, &[1; 16], b"");
        let signature = device.sign(&message).unwrap();
        assert_eq!((public.len(), signature.len()), (1952, 3309));
        assert!(verify(&public, &message, &signature));
        assert!(!verify(&public, &message[1..], &signature));
        assert!(!verify(&public, &message, &signature[..64]));
        assert!(!verify(&public[..32], &message, &signature));
        assert!(!verify(
            &Identity::generate().unwrap().verify_key(),
            &message,
            &signature
        ));
    }
}
