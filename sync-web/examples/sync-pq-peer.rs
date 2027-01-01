use omacus_sync_web::desk::{b64_decode, b64_encode};
use omacus_sync_web::preview::PreviewPeer;
use serde_json::{Value, json};
use std::io::{self, BufRead};

fn main() {
    let peer = PreviewPeer::generate().unwrap();
    println!(
        "{}",
        json!({
            "sign": b64_encode(&peer.verify_key()),
            "receive": b64_encode(&peer.receive_key()),
        })
    );
    let mut lines = io::stdin().lock().lines();
    let line = lines.next().unwrap().unwrap();
    let other: Value = serde_json::from_str(&line).unwrap();
    let decode = |name: &str| b64_decode(other[name].as_str().unwrap()).unwrap();
    let pinned = decode("sign");
    println!("{}", peer.sample(&decode("receive")).unwrap());
    let line = lines.next().unwrap().unwrap();
    let sample: Value = serde_json::from_str(&line).unwrap();
    assert!(peer.accepts(
        &pinned,
        sample["body"].as_str().unwrap(),
        &b64_decode(sample["signature"].as_str().unwrap()).unwrap()
    ));
}
