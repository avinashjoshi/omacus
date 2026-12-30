use omacus_doc::Library;

fn reopen(lib: &mut Library) -> Library {
    Library::load(&lib.save()).unwrap()
}

#[test]
fn an_outside_append_keeps_both_saved_choices_until_picked() {
    let mut lib = Library::new();
    let local = "# Dock 1\nfare = 5\nmeal = 3";
    lib.reconcile("one", "# Dock 1\nfare = 4\nmeal = 2", None);
    let choices = lib.reconcile("one", local, Some("# Dock 1\nfare = 7\nmeal = 6"));
    lib.note_written("one", local);
    lib.reconcile("three", "# Dock 3\nfee = 1", None);
    lib.reconcile("three", "# Dock 3\nfee = 2", Some("# Dock 3\nfee = 4"));
    lib.note_written("three", "# Dock 3\nfee = 2");
    let mut lib = reopen(&mut lib);
    let before = lib.conflicts();
    assert_eq!(choices.len(), 2);
    assert_eq!(before.len(), 3);
    assert_eq!(choices, before[..2]);

    let appended = format!("{local}\ntip = 1\n");
    let pending = lib.reconcile("one", local, Some(&appended));
    lib.note_written("one", &appended);
    let mut lib = reopen(&mut lib);
    assert_eq!(lib.snapshot("one").unwrap(), appended);
    assert_eq!(lib.conflicts(), before);
    assert_eq!(pending, choices);

    assert!(lib.pick("one", &choices[0].line_id, true));
    let mut lib = reopen(&mut lib);
    assert_eq!(lib.snapshot("one").unwrap(), appended.replace("5", "7"));
    assert_eq!(lib.conflicts(), before[1..]);
    let edited = "# Dock 1\nfare = 7\nmeal = 3\ntip = 2\n";
    assert_eq!(lib.reconcile("one", edited, None), choices[1..]);
    assert!(lib.pick("one", &choices[1].line_id, false));
    let lib = reopen(&mut lib);
    assert_eq!(lib.snapshot("one").as_deref(), Some(edited));
    assert_eq!(lib.conflicts(), before[2..]);
}

#[test]
fn a_merged_choice_follows_the_same_line_past_repeated_context() {
    let mut a = Library::new();
    a.reconcile("trip", "milk\nmilk\nfare = 4\nmilk", None);
    let mut b = reopen(&mut a);
    a.reconcile("trip", "milk\nmilk\nfare = 5\nmilk", None);
    b.reconcile("trip", "milk\nmilk\nfare = 7\nmilk", None);
    let mut merged = a.union(b);
    let choices = merged.conflicts();
    assert_eq!(choices.len(), 1);
    let shown = merged.snapshot("trip").unwrap();
    let fare = shown.lines().nth(2).unwrap();
    let edited = format!("{fare}\n{shown}");
    merged.reconcile("trip", &edited, None);
    let mut lib = reopen(&mut merged);
    assert_eq!(lib.conflicts(), choices);
    let other = fare == choices[0].ours;
    let picked = if other {
        &choices[0].theirs
    } else {
        &choices[0].ours
    };
    assert!(lib.pick("trip", &choices[0].line_id, other));
    assert_eq!(
        lib.snapshot("trip").unwrap(),
        format!("{fare}\nmilk\nmilk\n{picked}\nmilk")
    );
}

#[test]
fn a_new_dispute_does_not_reopen_a_choice_picked_elsewhere() {
    let mut a = Library::new();
    a.reconcile("trip", "fare = 4\nmeal = 2", None);
    let old = a.reconcile("trip", "fare = 5\nmeal = 2", Some("fare = 7\nmeal = 2"));
    let mut b = reopen(&mut a);
    assert!(b.pick("trip", &old[0].line_id, true));
    let both = a.reconcile("trip", "fare = 5\nmeal = 3", Some("fare = 5\nmeal = 6"));
    assert_eq!(both.len(), 2);
    assert_eq!(both[0], old[0]);
    let mut merged = a.union(b);
    assert_eq!(merged.conflicts(), both[1..]);
    assert!(merged.pick("trip", &both[1].line_id, true));
    assert_eq!(merged.snapshot("trip").unwrap(), "fare = 7\nmeal = 6");
    assert!(reopen(&mut merged).conflicts().is_empty());
}

#[test]
fn changing_or_deleting_a_disputed_line_only_drops_its_own_choice() {
    let mut lib = Library::new();
    lib.reconcile("trip", "fare = 4\nmeal = 2", None);
    let choices = lib.reconcile("trip", "fare = 5\nmeal = 3", Some("fare = 7\nmeal = 6"));
    for edit in ["fare = 8\nmeal = 3", "meal = 3"] {
        let mut copy = reopen(&mut lib);
        copy.reconcile("trip", edit, None);
        let copy = reopen(&mut copy);
        assert_eq!(copy.conflicts(), choices[1..]);
        assert_eq!(copy.snapshot("trip").as_deref(), Some(edit));
    }
}
