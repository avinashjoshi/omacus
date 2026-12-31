use super::{linked_pair, start_relay};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::time::Duration;

#[test]
#[ignore = "runs the built Apple simulator suite with a disposable desktop peer"]
fn apple_foreground_peer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let (origin, access) = start_relay();
        let (mut desktop, _reader) = linked_pair(dir.path(), &origin, &access);
        for action in [
            "redirect", "large", "start", "match", "approve", "return", "check", "conflict",
            "delete", "finish",
        ] {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut lines = BufReader::new(&socket).lines();
            let line = lines.next().unwrap().unwrap();
            assert!(line.starts_with(&format!("GET /v1/{action} ")));
            while !lines.next().unwrap().unwrap().is_empty() {}
            let body = match action {
                "redirect" => {
                    write!(
                        socket,
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: /v1/unexpected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    continue;
                }
                "large" => {
                    write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: 8388609\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    continue;
                }
                "start" => {
                    desktop.start_invite().unwrap();
                    json!({"port":origin.rsplit(':').next().unwrap().parse::<u16>().unwrap(),
                           "code":desktop.invite_code()})
                }
                "match" => {
                    desktop.poll_requests().unwrap();
                    desktop.open_approve();
                    json!({"numbers":desktop.numbers(),"words":desktop.four_words()})
                }
                "approve" => {
                    desktop.approve().unwrap();
                    desktop.done();
                    json!({})
                }
                "return" => {
                    desktop.sync_now().unwrap();
                    assert!(desktop.page_text("ferry") == Some("Ferry\n5 × 6"));
                    assert!(desktop.page_text("private_note").is_none());
                    desktop.note_edit("map", "Map\nroute 7");
                    desktop.sync_now().unwrap();
                    json!({})
                }
                "check" => {
                    desktop.sync_now().unwrap();
                    assert!(desktop.page_text("trip") == Some("Trip\ntrain 18"));
                    assert!(desktop.page_text("private_note").is_none());
                    json!({})
                }
                "conflict" => {
                    desktop.note_edit("trip", "Trip\ntrain 20");
                    desktop.sync_now().unwrap();
                    json!({})
                }
                "delete" => {
                    desktop.sync_now().unwrap();
                    assert!(desktop.page_text("trip") == Some("Trip\ntrain 20"));
                    desktop.delete_page("trip");
                    desktop.sync_now().unwrap();
                    json!({})
                }
                "finish" => {
                    desktop.sync_now().unwrap();
                    assert!(desktop.page_text("trip").is_none());
                    json!({})
                }
                _ => unreachable!(),
            }
            .to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        done.send(()).unwrap();
    });
    let result = Command::new("bash")
        .args(["apple/simulator.sh", "phone", "test"])
        .env("TEST_RUNNER_OMACUS_PEER_PORT", port.to_string())
        .status()
        .unwrap();
    assert!(result.success());
    received
        .recv_timeout(Duration::from_secs(5))
        .expect("Simulator did not complete desktop exchange");
}
