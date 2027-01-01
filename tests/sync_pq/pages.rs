//! Offline-only transport experiment. The test supplies the exact expected
//! snapshots and key out of band. Nothing here establishes membership or trust.

use super::{MAX_COUNT, MEMBER, SIGNATURE, count, history, preview, signed};
use base64::{Engine, engine::general_purpose::STANDARD};

const FIELDS: usize = 8 + 32 + 16;
const PAGE: usize = FIELDS + 2 + MAX_COUNT * MEMBER + SIGNATURE;
const ENCODED: usize = PAGE.div_ceil(3) * 4;

fn pages(peer: &preview::Identity, rows: &[u16], revision: u8) -> Vec<Vec<u8>> {
    rows.iter()
        .enumerate()
        .map(|(index, n)| {
            let mut body = (index as u64).to_be_bytes().to_vec();
            body.resize(FIELDS, revision);
            body.extend(n.to_be_bytes());
            body.resize(body.len() + usize::from(*n) * MEMBER, revision);
            signed(body, peer)
        })
        .collect()
}

fn encode(pages: &[Vec<u8>]) -> Vec<String> {
    pages.iter().map(|p| STANDARD.encode(p)).collect()
}

fn receive<'a>(
    local: &mut Vec<Vec<u8>>,
    expected: &[Vec<u8>],
    key: &[u8],
    incoming: impl IntoIterator<Item = &'a String>,
) -> Option<usize> {
    if !(1..=MAX_COUNT).contains(&expected.len()) || !expected.starts_with(local) {
        return None;
    }
    let mut staged = Vec::new();
    let mut stream = incoming.into_iter();
    for pin in &expected[local.len()..] {
        let encoded = stream.next()?;
        if encoded.len() > ENCODED {
            return None;
        }
        let page = STANDARD.decode(encoded).ok()?;
        if page.len() > PAGE || page != *pin {
            return None;
        }
        let (body, signature) = page.split_last_chunk::<SIGNATURE>()?;
        let mut rows = body.get(FIELDS..)?;
        let n = count(&mut rows)?;
        if rows.len() != n * MEMBER || !preview::verify(key, body, signature) {
            return None;
        }
        staged.push(page);
    }
    if stream.next().is_some() {
        return None;
    }
    let verified = staged.len();
    local.append(&mut staged);
    Some(verified)
}

#[test]
fn full_and_incremental_transfers_preserve_exact_snapshots() {
    let peer = preview::Identity::generate().unwrap();
    let key = peer.verify_key();
    let mut churn = vec![1, 2, 3];
    churn.extend([2, 3].repeat(30));
    for (rows, largest, bytes, encoded) in [
        (vec![1, 2, 3, 4, 5, 6], 22_279, 86_394, 115_200),
        (churn, 12_823, 703_833, 938_568),
        (vec![64; 64], 205_095, 13_126_080, 17_501_440),
    ] {
        let pins = pages(&peer, &rows, 1);
        let wire = encode(&pins);
        assert_eq!(pins.iter().map(Vec::len).max(), Some(largest));
        assert_eq!(pins.iter().map(Vec::len).sum::<usize>(), bytes);
        assert_eq!(history(&rows).len(), bytes + 18);
        assert_eq!(wire.iter().map(String::len).sum::<usize>(), encoded);
        let mut local = Vec::new();
        let start = std::time::Instant::now();
        assert_eq!(receive(&mut local, &pins, &key, &wire), Some(rows.len()));
        eprintln!(
            "{} pages, {bytes} decoded bytes: {:?}",
            rows.len(),
            start.elapsed()
        );
        assert_eq!(local, pins);
        local.pop();
        assert_eq!(
            receive(&mut local, &pins, &key, &wire[rows.len() - 1..]),
            Some(1)
        );
        assert_eq!(local, pins);
        assert_eq!(receive(&mut local, &pins, &key, &[]), Some(0));
    }
}

#[test]
fn incomplete_or_mixed_delivery_never_installs_a_partial_suffix() {
    let peer = preview::Identity::generate().unwrap();
    let key = peer.verify_key();
    let pins = pages(&peer, &[1, 2, 3, 2, 3], 1);
    let prior = &pins[..2];
    let suffix = encode(&pins[2..]);
    let mut local = prior.to_vec();
    let mut reject = |wire: &[String]| {
        assert_eq!(receive(&mut local, &pins, &key, wire), None);
        assert_eq!(local, prior);
    };
    for end in 0..suffix.len() {
        reject(&suffix[..end]);
    }
    let mut swapped = suffix.clone();
    swapped.swap(0, 2);
    reject(&swapped);
    let mut extra = suffix.clone();
    extra.push(suffix[0].clone());
    reject(&extra);
    let other = pages(&peer, &[1, 2, 3, 2, 3], 2);
    for replacement in [
        suffix[0].clone(),
        STANDARD.encode(&other[4]),
        suffix[2][..suffix[2].len() - 4].to_owned(),
        "A".repeat(ENCODED + 4),
    ] {
        let mut broken = suffix.clone();
        broken[2] = replacement;
        reject(&broken);
    }
    assert_eq!(
        receive(&mut local, &other, &key, &encode(&other[2..])),
        None
    );
    assert_eq!(local, prior);
    assert_eq!(receive(&mut local, &pins, &key, &suffix), Some(3));
    assert_eq!(local, pins);
}

#[test]
fn matching_pins_do_not_bypass_verification_or_limits() {
    let peer = preview::Identity::generate().unwrap();
    let key = peer.verify_key();
    let reject = |pins: &[Vec<u8>]| {
        let mut local = Vec::new();
        assert_eq!(receive(&mut local, pins, &key, &encode(pins)), None);
        assert!(local.is_empty());
    };
    reject(&[]);
    reject(&pages(&peer, &[0], 1));
    reject(&pages(&peer, &[65], 1));
    let mut pins = pages(&peer, &[1, 2], 1);
    reject(&vec![pins[0].clone(); 65]);
    *pins[1].last_mut().unwrap() ^= 1;
    reject(&pins);
}
