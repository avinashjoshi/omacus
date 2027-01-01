use base64::{Engine, engine::general_purpose::STANDARD};
use getrandom::SysRng;
use libcrux_hmac_drbg::{GenerateError, HmacDrbgSha256, InstantiateFromRngError};
use libcrux_ml_dsa::ml_dsa_65::{
    MLDSA65Signature, MLDSA65SigningKey, MLDSA65VerificationKey, portable,
};
use ml_dsa::{KeyInit, MlDsa65, Signature, VerifyingKey};
use rand_core::{TryCryptoRng, TryRng};
use serde_json::Value;
use zeroize::Zeroizing;

fn verify(key: &[u8], message: &[u8], context: &[u8], signature: &[u8]) -> bool {
    let (Ok(key), Ok(signature)) = (key.try_into(), signature.try_into()) else {
        return false;
    };
    portable::verify(
        &MLDSA65VerificationKey::new(key),
        message,
        context,
        &MLDSA65Signature::new(signature),
    )
    .is_ok()
}

fn generate(drbg: &mut HmacDrbgSha256, bytes: &mut [u8; 32]) -> Result<(), GenerateError> {
    drbg.generate(bytes, &[])
}

fn sign(
    message: &[u8],
    context: &[u8],
    drbg: Result<HmacDrbgSha256, InstantiateFromRngError>,
    mut fill: impl FnMut(&mut HmacDrbgSha256, &mut [u8; 32]) -> Result<(), GenerateError>,
) -> Option<(MLDSA65VerificationKey, MLDSA65Signature)> {
    let mut drbg = drbg.ok()?;
    let mut random = Zeroizing::new([0; 32]);
    fill(&mut drbg, &mut random).ok()?;
    let mut private = Box::new(Zeroizing::new([0; MLDSA65SigningKey::len()]));
    let mut public = MLDSA65VerificationKey::zero();
    portable::generate_key_pair_mut(*random, &mut private, public.as_ref_mut());
    fill(&mut drbg, &mut random).ok()?;
    let mut signature = MLDSA65Signature::zero();
    portable::sign_mut(&private, message, context, *random, signature.as_ref_mut()).ok()?;
    Some((public, signature))
}

struct FailSource {
    calls: usize,
    fail_at: usize,
}

impl TryCryptoRng for FailSource {}

impl TryRng for FailSource {
    type Error = std::io::Error;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        SysRng.try_next_u32().map_err(std::io::Error::other)
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        SysRng.try_next_u64().map_err(std::io::Error::other)
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        self.calls += 1;
        if self.calls == self.fail_at {
            return Err(std::io::Error::other("fixture source failure"));
        }
        SysRng.try_fill_bytes(dst).map_err(std::io::Error::other)
    }
}

fn check() {
    let rows: Vec<Value> = serde_json::from_str(include_str!("../vectors.json")).unwrap();
    assert_eq!(rows.len(), 7);
    let mut signed = 0;
    for row in rows {
        let bytes = |field: &str| STANDARD.decode(row[field].as_str().unwrap()).unwrap();
        let message = bytes("message");
        let context = bytes("context");
        assert_eq!(
            verify(&bytes("pk"), &message, &context, &bytes("signature")),
            row["expected"].as_bool().unwrap(),
            "{}",
            row["name"]
        );
        if !row["name"].as_str().unwrap().starts_with("native-") {
            continue;
        }
        for context in [b"".as_slice(), b"garden"] {
            let drbg = HmacDrbgSha256::new_from_rng(&mut SysRng, &[]);
            let (key, sig) = sign(&message, context, drbg, generate).unwrap();
            let (pk, signature) = (key.as_slice(), sig.as_slice());
            assert_eq!((pk.len(), signature.len()), (1952, 3309));
            let reference = VerifyingKey::<MlDsa65>::new_from_slice(pk).unwrap();
            let decoded = Signature::try_from(signature).unwrap();
            assert!(reference.verify_with_context(&message, context, &decoded));
            assert!(!reference.verify_with_context(&message, b"other", &decoded));
            assert!(verify(pk, &message, context, signature));
            assert!(!verify(pk, &message[1..], context, signature));
            assert!(!verify(pk, &message, b"other", signature));
            assert!(!verify(&pk[1..], &message, context, signature));
            assert!(!verify(pk, &message, context, &signature[1..]));
            signed += 1;
        }
    }
    assert_eq!(signed, 10);
    let fresh = || HmacDrbgSha256::new_from_rng(&mut SysRng, &[]);
    assert!(sign(b"fixture", &[0; 256], fresh(), generate).is_none());
    assert!(
        sign(
            b"fixture",
            b"",
            Err(InstantiateFromRngError::InputTooLarge),
            generate
        )
        .is_none()
    );
    for failure in [1, 2] {
        let mut source = FailSource {
            calls: 0,
            fail_at: failure,
        };
        let drbg = HmacDrbgSha256::new_from_rng(&mut source, &[]);
        assert_eq!(source.calls, failure);
        assert!(matches!(drbg, Err(InstantiateFromRngError::RngError)));
        assert!(sign(b"fixture", b"", drbg, generate).is_none());

        let mut calls = 0;
        let result = sign(b"fixture", b"", fresh(), |drbg, bytes| {
            calls += 1;
            if calls == failure {
                return Err(GenerateError::ReseedRequired);
            }
            generate(drbg, bytes)
        });
        assert_eq!(calls, failure);
        assert!(result.is_none());
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn check_mobile_signatures() -> i32 {
    i32::from(std::panic::catch_unwind(check).is_ok())
}

#[test]
fn public_vectors_and_interop() {
    check();
}
