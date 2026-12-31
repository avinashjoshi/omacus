use super::*;
use omacus_engine::sync_keys::{SyncMeta, Tombstone};

fn book() -> Library {
    let mut book = Library::new();
    book.reconcile("a", "Tickets\nbus 4\nrail 9", None);
    book.reconcile("b", "Map", None);
    book
}

fn pages(mut book: Library) -> PageSet {
    PageSet {
        pages: book
            .page_ids()
            .into_iter()
            .map(|id| {
                let text = book.snapshot(&id).unwrap();
                (id, text)
            })
            .collect(),
        doc: book.save(),
        meta: SyncMeta::default(),
    }
}

#[test]
fn only_explicit_plain_pages_can_join() {
    let mut local = book();
    assert!(selection(&local.save(), &[]).unwrap().is_empty());
    assert_eq!(selection(&local.save(), &["a", "a"]), Err(Error::Invalid));
    assert_eq!(selection(&local.save(), &["missing"]), Err(Error::Invalid));
    local.reconcile("b", "OMACUS-LOCK/1\nopaque", None);
    assert!(selection(&local.save(), &["b"]).is_err());
    assert!(local.add_conflict_on("a", "bus 4", "bus 5"));
    assert_eq!(selection(&local.save(), &["a"]), Err(Error::NeedsReview));
    let mut shared = book();
    shared.note_seen("sample", 10, 0);
    assert_eq!(selection(&shared.save(), &["a"]), Err(Error::NeedsReview));
}

#[test]
fn locked_folders_sealed_pages_and_conflicted_objects_stop_the_import() {
    let mut remote = book();
    remote.reconcile("b", "OMACUS-LOCK/1\nopaque", None);
    let packed = pages(remote).to_bytes().unwrap();
    assert!(matches!(
        checked_pages(&packed, &[]),
        Err(Error::NeedsReview)
    ));
    let packed = pages(book()).to_bytes().unwrap();
    let mut slot = Slot {
        page_id: String::new(),
        object_id: [0; 16],
        hash: [0; 32],
        content_key: [0; 32],
        vault_id: [0; 16],
        revision: 1,
        server_rev: 1,
        doc: br#"{"sidebar":[{"id":"folder","kind":"folder","lock":{}}],"trash":[]}"#.to_vec(),
    };
    assert!(matches!(
        checked_pages(&packed, std::slice::from_ref(&slot)),
        Err(Error::NeedsReview)
    ));
    let mut conflicted = book();
    assert!(conflicted.add_conflict_on("a", "bus 4", "bus 8"));
    slot.page_id = "a".into();
    slot.doc = conflicted.save();
    assert!(matches!(
        checked_pages(&packed, &[slot]),
        Err(Error::NeedsReview)
    ));
}

#[test]
fn never_reuse_an_id_from_trash_or_an_exclusion() {
    let mut remote = book();
    assert!(remote.note_vault(r#"{"trash":[{"id":"old","text":"discarded"}]}"#));
    let mut set = pages(remote);
    set.meta.membership.push(PageMember {
        id: "excluded".into(),
        rev: 2,
        in_vault: false,
    });
    set.meta.tombstones.push(Tombstone {
        id: "deleted".into(),
        rev: 3,
    });
    for id in ["excluded", "deleted", "a", "old"] {
        assert_eq!(
            check_new(&set, [&id.to_owned()].into_iter()),
            Err(Error::NeedsReview),
            "{id}"
        );
    }
}

#[test]
fn disjoint_line_edits_merge_without_reordering_the_manifest() {
    let mut remote = book();
    remote.reconcile("a", "Coach\nbus 4\nrail 9", None);
    let mut set = pages(remote);
    let session = Session(State {
        version: 1,
        device: Zeroizing::new(Vec::new()),
        revision: 1,
        base: pages(book()).pages.into_iter().collect(),
        pending: Pages::from([("a".into(), "Tickets\nbus 4\nrail 10".into())]),
        approval: None,
    });
    assert!(session.apply(&mut set).unwrap());
    assert_eq!(set.pages[0], ("a".into(), "Coach\nbus 4\nrail 10".into()));
    assert_eq!(set.pages[1], ("b".into(), "Map".into()));
}
