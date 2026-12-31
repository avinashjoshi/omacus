use super::{library, linked_pair, start_relay};
use omacus_mobile::sync::{Error, Pairing, Request, Session};
use serde_json::Value;

fn loopback(origin: &str) -> impl FnMut(Request) -> Result<(u16, Value), Error> + '_ {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .proxy(None)
        .build()
        .into();
    move |request| {
        let mut builder = ureq::http::Request::builder()
            .method(request.method)
            .uri(format!("{origin}{}", request.path));
        for (name, value) in request.headers {
            builder = builder.header(name, value);
        }
        if request.method == "PUT" {
            let value: Value = serde_json::from_slice(&request.body).unwrap();
            assert_eq!(value["drop"].as_array().unwrap().len(), 0);
            for secret in ["private_note", "milk 7182", "train 18", "ferry 5"] {
                assert!(!value.to_string().contains(secret));
            }
        }
        let mut response = agent
            .run(builder.body(request.body.as_slice()).unwrap())
            .map_err(|_| Error::Offline)?;
        let status = response.status().as_u16();
        let bytes = response.body_mut().read_to_vec().unwrap();
        Ok((status, serde_json::from_slice(&bytes).unwrap()))
    }
}

#[test]
fn native_mobile_joins_restarts_and_retries_against_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let (origin, code) = start_relay();
    let (mut desk, mut reader) = linked_pair(dir.path(), &origin, &code);
    desk.ensure_folder("journeys", "Journeys", None);
    desk.set_place("trip", Some("journeys"));
    assert!(desk.note_structural(r#"{"handles":[{"id":"trip","handle":"fares"}],"prefs":{"theme":"paper"},"trash":[{"id":"old","text":"discarded"}]}"#));
    desk.sync_now().unwrap();
    desk.start_invite().unwrap();
    let mut relay = loopback(&origin);
    let mut join = Pairing::request(&mut relay, desk.invite_code(), "Test phone").unwrap();
    assert!(!join.approved(&mut relay).unwrap());
    let (offline, _) = library(&[("ferry", "ferry 5"), ("private_note", "milk 7182")]);
    desk.poll_requests().unwrap();
    desk.open_approve();
    let numbers = desk.numbers();
    let words = desk.four_words();
    assert!(numbers == join.numbers() && words == join.four_words());
    let chosen = ["ferry"];
    assert!(matches!(
        join.confirm(&mut relay, &numbers, &words, &offline, &chosen),
        Err(Error::Waiting)
    ));
    desk.approve().unwrap();
    desk.done();
    assert!(join.approved(&mut relay).unwrap());
    assert!(matches!(
        join.confirm(&mut relay, "wrong", &words, &offline, &chosen),
        Err(Error::Mismatch)
    ));
    let mut phone = join
        .confirm(&mut relay, &numbers, &words, &offline, &chosen)
        .unwrap();
    assert_eq!(phone.page("trip"), Some("Trip\ntrain 8"));
    assert_eq!(phone.page("ferry"), Some("ferry 5"));
    assert_eq!(phone.page("private_note"), None);
    assert_eq!(phone.page_ids().count(), 3);
    assert!(phone.edit("private_note", "milk 7199").is_err());
    let checkpoint = phone.checkpoint().unwrap();
    let state = std::str::from_utf8(checkpoint.as_bytes()).unwrap();
    assert!(!state.contains("private_note") && !state.contains("milk 7182"));
    drop(phone);
    assert!(Session::reopen(&checkpoint.as_bytes()[..10]).is_err());
    let mut phone = Session::reopen(checkpoint.as_bytes()).unwrap();
    let lost = phone.sync(&mut |request: Request| {
        let put = request.method == "PUT";
        let reply = relay(request)?;
        if put {
            assert_eq!(reply.0, 200);
            return Err(Error::Offline);
        }
        Ok(reply)
    });
    assert_eq!(lost, Err(Error::Offline));
    drop(phone);
    let mut phone = Session::reopen(checkpoint.as_bytes()).unwrap();
    phone
        .sync(&mut |request: Request| {
            assert_ne!(request.method, "PUT");
            relay(request)
        })
        .unwrap();
    reader.sync_now().unwrap();
    assert_eq!(reader.page_text("ferry"), Some("ferry 5"));
    assert_eq!(reader.page_text("private_note"), None);
    assert_eq!(reader.place_of("trip").as_deref(), Some("journeys"));
    let book = omacus_doc::Library::load_saved(&reader.library_bytes()).unwrap();
    let shown: Value = serde_json::from_str(&book.vault_present().unwrap()).unwrap();
    assert_eq!(shown["handles"][0]["handle"], "fares");
    assert_eq!(shown["prefs"]["theme"], "paper");
    assert_eq!(shown["trash"][0]["text"], "discarded");

    phone.edit("trip", "Trip\ntrain 18").unwrap();
    assert_eq!(
        phone.sync(&mut |_| Err(Error::Offline)),
        Err(Error::Offline)
    );
    let saved = phone.checkpoint().unwrap();
    drop(phone);
    let mut phone = Session::reopen(saved.as_bytes()).unwrap();
    assert_eq!(phone.page("trip"), Some("Trip\ntrain 18"));
    let invalid = phone.sync(&mut |request: Request| {
        assert_ne!(request.method, "PUT");
        let objects = request.path.ends_with("/objects");
        let (status, mut response) = relay(request)?;
        if objects {
            response["objects"][0]["body"] = Value::String(String::new());
        }
        Ok((status, response))
    });
    assert_eq!(invalid, Err(Error::Invalid));
    assert!(phone.checkpoint().unwrap().as_bytes() == saved.as_bytes());
    desk.sync_now().unwrap();
    let mut writes = 0;
    phone
        .sync(&mut |request: Request| {
            if request.method == "PUT" {
                writes += 1;
                if writes == 1 {
                    desk.note_edit("map", "Map\nroute 7");
                    desk.sync_now().unwrap();
                }
            }
            relay(request)
        })
        .unwrap();
    assert_eq!(writes, 2);
    assert_eq!(phone.page("map"), Some("Map\nroute 7"));
    desk.sync_now().unwrap();
    assert_eq!(desk.page_text("trip"), Some("Trip\ntrain 18"));
    assert_eq!(desk.page_text("map"), Some("Map\nroute 7"));
    assert_eq!(desk.page_text("private_note"), None);
    assert_eq!(desk.place_of("trip").as_deref(), Some("journeys"));

    phone.edit("trip", "Trip\ntrain 19").unwrap();
    desk.note_edit("trip", "Trip\ntrain 20");
    desk.sync_now().unwrap();
    assert_eq!(phone.sync(&mut relay), Err(Error::Conflict));
    assert_eq!(phone.page("trip"), Some("Trip\ntrain 19"));
    assert_eq!(desk.page_text("trip"), Some("Trip\ntrain 20"));
    desk.delete_page("trip");
    desk.sync_now().unwrap();
    assert_eq!(phone.sync(&mut relay), Err(Error::NeedsReview));
    assert_eq!(phone.page("trip"), Some("Trip\ntrain 19"));
}
