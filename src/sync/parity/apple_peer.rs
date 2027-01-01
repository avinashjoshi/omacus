use super::{linked_pair, start_relay};
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
#[ignore = "runs the built Apple simulator suite with a disposable desktop peer"]
fn apple_foreground_peer() {
    let (service, _, receipt) = peer(Client::Apple);
    let (ui, relay, edited) = peer(Client::AppleUi);
    let result = Command::new("bash")
        .args(["apple/simulator.sh", "phone", "test"])
        .env("TEST_RUNNER_OMACUS_PEER_PORT", service.to_string())
        .env("TEST_RUNNER_OMACUS_UI_CONTROL", ui.to_string())
        .env("TEST_RUNNER_OMACUS_UI_RELAY", relay.to_string())
        .status()
        .unwrap();
    assert!(result.success());
    for received in [receipt, edited] {
        received
            .recv_timeout(Duration::from_secs(5))
            .expect("Simulator did not complete desktop exchange");
    }
}

#[test]
#[ignore = "runs the installed Android fixture with a disposable desktop peer"]
fn android_foreground_peer() {
    let (control, relay, receipt) = peer(Client::Android);
    let result = Command::new("bash")
        .arg("android/tests/run.sh")
        .args([control.to_string(), relay.to_string()])
        .status()
        .unwrap();
    assert!(result.success());
    receipt
        .recv_timeout(Duration::from_secs(5))
        .expect("Android did not complete desktop exchange");
    let (control, relay, receipt) = peer(Client::AndroidUi);
    let result = Command::new("python3")
        .arg("android/tests/shared.py")
        .args([control.to_string(), relay.to_string()])
        .status()
        .unwrap();
    assert!(result.success());
    receipt
        .recv_timeout(Duration::from_secs(5))
        .expect("Android editor did not complete desktop exchange");
}

enum Client {
    Apple,
    AppleUi,
    Android,
    AndroidUi,
}

fn request(listener: &TcpListener, action: &str) -> TcpStream {
    let (socket, _) = listener.accept().unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut lines = BufReader::new(&socket).lines();
    let line = lines.next().unwrap().unwrap();
    assert!(line.starts_with(&format!("GET /v1/{action} ")));
    while !lines.next().unwrap().unwrap().is_empty() {}
    socket
}

fn prepare_invite(
    listener: &TcpListener,
    mut socket: TcpStream,
    prepare: impl FnOnce() + Send,
) -> TcpStream {
    std::thread::scope(|scope| {
        let started = Instant::now();
        let invite = scope.spawn(prepare);
        let mut polls = 0;
        loop {
            socket
                .write_all(
                    b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            drop(socket);
            socket = request(listener, "start");
            polls += 1;
            if invite.is_finished() {
                invite.join().unwrap();
                eprintln!(
                    "Desktop invitation ready after {polls} polls ({:?})",
                    started.elapsed()
                );
                return socket;
            }
        }
    })
}

#[test]
fn slow_invite_does_not_hold_start_open_or_issue_a_second_code() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let socket = request(&listener, "start");
        let mut ready = prepare_invite(&listener, socket, move || {
            gate.recv_timeout(Duration::from_secs(10)).unwrap();
        });
        ready.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let start = || {
        assert!(Instant::now() < deadline, "invitation never became ready");
        let mut socket = TcpStream::connect(addr).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        socket.write_all(b"GET /v1/start HTTP/1.1\r\n\r\n").unwrap();
        BufReader::new(socket).lines().next().unwrap().unwrap()
    };
    assert_eq!(start(), "HTTP/1.1 202 Accepted");
    assert_eq!(start(), "HTTP/1.1 202 Accepted");
    release.send(()).unwrap();
    loop {
        let status = start();
        if status == "HTTP/1.1 200 OK" {
            break;
        }
        assert_eq!(status, "HTTP/1.1 202 Accepted");
    }
    server.join().unwrap();
}

fn peer(client: Client) -> (u16, u16, std::sync::mpsc::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, received) = std::sync::mpsc::channel();
    let (origin, access) = start_relay();
    let relay = origin.rsplit(':').next().unwrap().parse::<u16>().unwrap();
    std::thread::spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let (mut desktop, _reader) = linked_pair(dir.path(), &origin, &access);
        let actions: &[&str] = if matches!(client, Client::AppleUi) {
            &["start", "match", "approve", "return", "edited"]
        } else if matches!(client, Client::AndroidUi) {
            &[
                "start", "match", "approve", "return", "edited", "conflict", "delete", "finish",
            ]
        } else {
            &[
                "redirect", "large", "start", "match", "approve", "return", "check", "conflict",
                "delete", "finish",
            ]
        };
        for &action in actions {
            let mut socket = request(&listener, action);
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
                    if matches!(client, Client::Apple) {
                        socket = prepare_invite(&listener, socket, || desktop.start_invite().unwrap());
                    } else {
                        desktop.start_invite().unwrap();
                    }
                    json!({"port":relay,"code":desktop.invite_code()})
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
                    if matches!(client, Client::Android) {
                        assert!(desktop.page_text("normal_note") == Some("Quick calculation\n2 × 4"));
                    }
                    assert!(desktop.page_text("private_note").is_none());
                    assert!(desktop.page_text("local-quick-calculation").is_none());
                    desktop.note_edit("map", "Map\nroute 7");
                    desktop.sync_now().unwrap();
                    json!({})
                }
                "edited" => {
                    desktop.sync_now().unwrap();
                    let expected = if matches!(client, Client::AndroidUi) {
                        "Ferry\n5 × 6\n12 * 50\n18 * 24"
                    } else {
                        "Ferry\n5 × 6\n18 × 24"
                    };
                    assert!(desktop.page_text("ferry") == Some(expected));
                    assert!(desktop.page_text("private_note").is_none());
                    assert!(desktop.page_text("local-quick-calculation").is_none());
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
    (port, relay, received)
}
