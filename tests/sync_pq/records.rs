//! Test-only size model. The outer signature is real; list signatures, keys and
//! wraps are padding. Reading these fixtures never authorizes a device.

use omacus_engine::sync_keys::*;
use omacus_relay::store::{Store, StoreError};
use omacus_sync_web::desk::hex;

#[path = "pages.rs"]
mod pages;

const MAGIC: &[u8] = b"OMACUS-TEST/1\n";
const SIGNATURE: usize = 3309;
const MEMBER: usize = 16 + 1952 + 1184;
const WRAP: usize = 16 + 1088 + 32 + 1184 + 16;
const RECOVERY_WRAP: usize = 2 + 16 + 1088 + 32 + 16;
const MAX_RECORD: usize = 1024 * 1024;
const MAX_HISTORY: usize = 256 * 1024;
const MAX_COUNT: usize = 64;

fn count(input: &mut &[u8]) -> Option<usize> {
    let n = usize::from(u16::from_be_bytes(input.split_off(..2)?.try_into().ok()?));
    (1..=MAX_COUNT).contains(&n).then_some(n)
}

fn chunk<'a>(input: &mut &'a [u8], limit: usize) -> Option<&'a [u8]> {
    let len = u32::from_be_bytes(input.split_off(..4)?.try_into().ok()?) as usize;
    if len == 0 || len > limit {
        return None;
    }
    input.split_off(..len)
}

fn read_fixture<'a>(bytes: &'a [u8], signer: &[u8; 16], key: &[u8]) -> Option<&'a [u8]> {
    if bytes.len() > MAX_RECORD {
        return None;
    }
    let (message, signature) = bytes.split_last_chunk::<SIGNATURE>()?;
    let mut input = message.strip_prefix(MAGIC)?.strip_prefix(b"\x08personal")?;
    input.split_off(..8 + 32 + 16)?;
    let mut history = chunk(&mut input, MAX_HISTORY)?.strip_prefix(b"OMACUS-DEVICES/1")?;
    let mut members = 0;
    for _ in 0..count(&mut history)? {
        history.split_off(..8 + 32 + 16 + SIGNATURE)?;
        members = count(&mut history)?;
        history.split_off(..members * MEMBER)?;
    }
    if !history.is_empty() || chunk(&mut input, RECOVERY_WRAP)?.len() != RECOVERY_WRAP {
        return None;
    }
    let wraps = count(&mut input)?;
    if wraps + 1 != members {
        return None;
    }
    for _ in 0..wraps {
        if chunk(&mut input, WRAP)?.len() != WRAP {
            return None;
        }
    }
    let page = chunk(&mut input, MAX_RECORD)?;
    (input == signer && preview::verify(key, message, signature)).then_some(page)
}

fn history(counts: &[u16]) -> Vec<u8> {
    let mut bytes = b"OMACUS-DEVICES/1".to_vec();
    bytes.extend((counts.len() as u16).to_be_bytes());
    for &n in counts {
        bytes.resize(bytes.len() + 8 + 32 + 16 + SIGNATURE, 0);
        bytes.extend(n.to_be_bytes());
        bytes.resize(bytes.len() + usize::from(n) * MEMBER, 0);
    }
    bytes
}

fn padded(bytes: &mut Vec<u8>, len: usize) {
    bytes.extend((len as u32).to_be_bytes());
    bytes.resize(bytes.len() + len, 0);
}

fn fixture(chain: &[u8], devices: u16, page: usize, signer: &[u8; 16]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(b"\x08personal");
    bytes.resize(bytes.len() + 8 + 32 + 16, 0);
    bytes.extend((chain.len() as u32).to_be_bytes());
    bytes.extend(chain);
    padded(&mut bytes, RECOVERY_WRAP);
    bytes.extend(devices.to_be_bytes());
    for _ in 0..devices {
        padded(&mut bytes, WRAP);
    }
    padded(&mut bytes, page);
    bytes.extend(signer);
    bytes
}

fn signed(mut bytes: Vec<u8>, peer: &preview::Identity) -> Vec<u8> {
    let signature = peer.sign(&bytes).unwrap();
    bytes.extend(signature);
    bytes
}

#[test]
fn preview_reads_only_exact_signed_fixture_bytes() {
    let peer = preview::Identity::generate().unwrap();
    let key = peer.verify_key();
    let signer = [5; 16];
    let read = |bytes: &[u8]| read_fixture(bytes, &signer, &key).is_some();
    let chain = history(&[1, 2, 3, 4, 5, 6]);
    let message = fixture(&chain, 5, 84, &signer);
    let record = signed(message.clone(), &peer);
    assert_eq!(record.len(), 102_768);
    assert!(read(&record));
    assert!(ServerView::parse(&record).is_err());
    assert!(!read(&message));
    assert!(!read(&record[..record.len() - 1]));
    assert!(read_fixture(&record, &RECOVERY_ID, &key).is_none());
    let other = preview::Identity::generate().unwrap();
    assert!(read_fixture(&record, &signer, &other.verify_key()).is_none());
    let mut changed = record.clone();
    changed[message.len() - 17] ^= 1;
    assert!(!read(&changed));
    changed = record;
    changed.push(0);
    assert!(!read(&changed));

    let mut unsupported = message.clone();
    unsupported[MAGIC.len() - 2] = b'2';
    assert!(!read(&signed(unsupported, &peer)));
    let offset = MAGIC.len() + 9 + 8 + 32 + 16;
    let mut oversized = message.clone();
    oversized[offset..offset + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(!read(&signed(oversized, &peer)));
    let wrap = offset + 4 + chain.len() + 4 + RECOVERY_WRAP + 2;
    let mut oversized = message;
    oversized[wrap..wrap + 4].copy_from_slice(&((WRAP + 1) as u32).to_be_bytes());
    oversized.insert(wrap + 4, 0);
    assert!(!read(&signed(oversized, &peer)));
    let overhead = fixture(&chain, 5, 0, &signer).len() + SIGNATURE;
    for extra in [0, 1] {
        let bytes = fixture(&chain, 5, MAX_RECORD - overhead + extra, &signer);
        assert_eq!(read(&signed(bytes, &peer)), extra == 0);
    }
}

#[test]
fn recovery_and_churn_have_separate_history_and_record_budgets() {
    let recovery = preview::Identity::generate().unwrap();
    let key = recovery.verify_key();
    let accepts = |chain: &[u8], devices| {
        let bytes = signed(fixture(chain, devices, 128, &RECOVERY_ID), &recovery);
        read_fixture(&bytes, &RECOVERY_ID, &key).is_some()
    };
    let mut churn = vec![1, 2, 3, 2, 3, 2, 3];
    assert_eq!(history(&churn).len(), 74_019);
    assert!(accepts(&history(&churn), 2));
    assert!(!accepts(&history(&churn), 1));
    churn.extend([2, 3].repeat(10));
    assert!(history(&churn).len() > MAX_HISTORY);
    assert!(!accepts(&history(&churn), 2));
    assert!(!accepts(&history(&[65]), 64));
    assert!(!accepts(&history(&[]), 1));
    let mut trailing = history(&[1, 2]);
    trailing.push(0);
    assert!(!accepts(&trailing, 1));
}

#[test]
fn approval_and_local_storage_hit_their_own_limits_before_the_manifest() {
    let vault = VaultKey::generate().unwrap();
    let device = DeviceKeys::generate().unwrap();
    let account = [4; 32];
    let store = |chain: &[u8]| store_device(&device, &vault, &account, 1, chain, &[], &[], true, 1);
    let approve = |chain: &[u8], wrap| {
        Store::new().approve(&hex(&account), "absent", chain.to_vec(), vec![0; wrap])
    };
    let four = history(&[1, 2, 3, 4, 5]);
    let five = history(&[1, 2, 3, 4, 5, 6]);
    assert_eq!((four.len(), five.len()), (64_133, 86_412));
    let mut boundary = four.clone();
    boundary.resize(65_536, 0);
    assert!(store(&boundary).is_ok());
    assert_eq!(approve(&boundary, 128), Err(StoreError::Unknown));
    boundary.push(0);
    assert!(store(&boundary).is_err());
    assert_eq!(approve(&boundary, 128), Err(StoreError::Unreadable));
    assert!(store(&four).is_ok());
    assert!(store(&five).is_err());
    assert_eq!(approve(&four, 1024), Err(StoreError::Unknown));
    assert_eq!(approve(&four, 1025), Err(StoreError::Unreadable));
    assert_eq!(approve(&four, WRAP), Err(StoreError::Unreadable));
    assert_eq!(approve(&five, 128), Err(StoreError::Unreadable));
}

#[test]
fn signed_legacy_records_still_recover_after_joins_and_removals() {
    let root = RecoveryKey::from_entropy([3; 16])
        .accept()
        .unwrap()
        .root("")
        .unwrap();
    let account = root.account_public().unwrap();
    let recovery = recovery_public_key(&root).unwrap();
    let vault = VaultKey::generate().unwrap();
    let first = DeviceKeys::generate().unwrap();
    let initial = found_recovery(&root, &recovery).unwrap();
    let (mut chain, wrap) =
        admit_with_recovery(&root, &initial, &first.public(), &vault, 1, Some(&recovery)).unwrap();
    let mut wraps = vec![wrap];
    for i in 0..6 {
        let newcomer = DeviceKeys::generate().unwrap().public();
        let (next, wrap) = approve(&first, &chain, &newcomer, &vault, 1, Some(&recovery)).unwrap();
        if i < 4 {
            chain = next;
            wraps.push(wrap);
        } else {
            chain = remove_device(&first, &next, newcomer.id()).unwrap();
        }
    }
    assert_eq!(chain.devices().unwrap().len(), 6);
    let mut view = ServerView {
        epoch: 1,
        account,
        chain,
        device_wraps: wraps,
        phrase_wrap: wrap_vault_for_recovery(&recovery, &vault, 1).unwrap(),
        key_id: *vault.id(),
        page: seal_page(&vault, 1, b"garden", b"tulips").unwrap(),
        version: 1,
        signer: None,
        signature: None,
    };
    for version in [1, 2] {
        if version == 2 {
            view.page = seal_manifest(&vault, 1, b"manifest", b"garden", 7).unwrap();
        }
        let bare = view.to_bytes(version);
        let bytes =
            append_record_signature(&bare, &RECOVERY_ID, &root.account_signing_secret().unwrap());
        let parsed = ServerView::parse(&bytes).unwrap();
        parsed.chain.verify().unwrap();
        assert!(recovery_signed_record(&parsed, &account));
        assert!(read_fixture(&bytes, &RECOVERY_ID, &account).is_none());
        assert!(trust_signature(&ServerView::parse(&bare).unwrap(), true).is_err());
        let recovered = open_recovery_wrap(&root, &parsed.phrase_wrap, 1, &parsed.key_id).unwrap();
        if version == 1 {
            assert_eq!(
                open_page(&recovered, 1, b"garden", &parsed.page).unwrap(),
                b"tulips"
            );
        } else {
            assert_eq!(
                open_manifest_seal(&recovered, 1, b"manifest", &parsed.page, 7).unwrap(),
                b"garden"
            );
        }
    }
}
