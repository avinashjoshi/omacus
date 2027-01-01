use base64::{Engine, engine::general_purpose::STANDARD};
use libcrux_ml_dsa::ml_dsa_65::{MLDSA65Signature, MLDSA65VerificationKey, portable};
use ml_dsa::{KeyInit, MlDsa65, Signature, VerifyingKey};
use serde_json::Value;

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

fn sign(
    message: &[u8],
    context: &[u8],
    mut random: impl FnMut() -> Option<[u8; 32]>,
) -> Option<(MLDSA65VerificationKey, MLDSA65Signature)> {
    let pair = portable::generate_key_pair(random()?);
    let signature = portable::sign(&pair.signing_key, message, context, random()?).ok()?;
    Some((pair.verification_key, signature))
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
            let (key, sig) = sign(&message, context, || {
                let mut bytes = [0; 32];
                getrandom::fill(&mut bytes).ok()?;
                Some(bytes)
            })
            .unwrap();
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
    for failure in [1, 2] {
        let mut calls = 0;
        let result = sign(b"fixture", b"", || {
            calls += 1;
            (calls != failure).then_some([42; 32])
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
