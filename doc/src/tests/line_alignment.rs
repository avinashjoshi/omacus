use super::*;

fn merge_saved(
    base: &str,
    ours: &str,
    theirs: &str,
    from_disk: bool,
) -> (Vec<SourceLine>, Library) {
    let (bytes, pages) = device(base);
    let mut original = Library::load(&bytes).unwrap();
    let before = original.base_lines("trip");
    let mut merged = if from_disk {
        original.reconcile("trip", ours, Some(theirs));
        original
    } else {
        let a = edit(&bytes, &pages, ours);
        let b = edit(&bytes, &pages, theirs);
        Library::load(&a.0)
            .unwrap()
            .union(Library::load(&b.0).unwrap())
    };
    (before, Library::load(&merged.save()).unwrap())
}

fn check_independent_edits(from_disk: bool) {
    for n in [500, 501, 1_000] {
        let mut lines: Vec<_> = (1..=n).map(|i| format!("port {i} = {}", i + 10)).collect();
        let base = lines.join("\n");
        let mut local = lines.clone();
        local.remove(3);
        lines[n - 4] = "fare = 27".into();
        let (mut original, reopened) =
            merge_saved(&base, &local.join("\n"), &lines.join("\n"), from_disk);
        lines.remove(3);
        original.remove(3);
        assert_eq!(reopened.conflicts(), []);
        let text = reopened.snapshot("trip").unwrap();
        assert_eq!(text.lines().count(), n - 1);
        assert_eq!(text, lines.join("\n"));
        for (before, after) in original.iter().zip(reopened.base_lines("trip")) {
            assert_eq!(after.id, before.id);
            assert_eq!(after.exid, before.exid);
        }
    }
}

#[test]
fn a_disk_edit_survives_a_distant_deletion() {
    check_independent_edits(true);
}

#[test]
fn a_synced_edit_survives_a_distant_deletion() {
    check_independent_edits(false);
}

#[test]
fn only_the_contested_line_needs_a_choice_among_repeated_lines() {
    let mut lines = ["fare = 3", "fare = 3", ""].repeat(200);
    lines[3] = "closed";
    let base = lines.join("\n");
    lines[597] = "fare = 8";
    let theirs = lines.join("\n");
    lines[597] = "fare = 6";
    lines.remove(3);
    let ours = lines.join("\n");
    for from_disk in [false, true] {
        let (before, mut merged) = merge_saved(&base, &ours, &theirs, from_disk);
        let conflicts = merged.conflicts();
        assert_eq!(conflicts.len(), 1);
        let conflict = &conflicts[0];
        assert_eq!(conflict.line_id, before[597].id);
        let mut choices = [conflict.ours.as_str(), conflict.theirs.as_str()];
        choices.sort();
        assert_eq!(choices, ["fare = 6", "fare = 8"]);
        for other in [false, true] {
            let mut picked = Library::load(&merged.save()).unwrap();
            assert!(picked.pick("trip", &conflict.line_id, other));
            let reopened = Library::load(&picked.save()).unwrap();
            assert!(reopened.conflicts().is_empty());
            let chosen = if other {
                &conflict.theirs
            } else {
                &conflict.ours
            };
            assert_eq!(
                reopened.snapshot("trip").unwrap(),
                ours.replace("fare = 6", chosen)
            );
        }
    }
}

#[test]
fn sparse_edits_use_the_same_repeated_line_ties_as_the_small_table() {
    let pages: Vec<Vec<String>> = (1..64u32)
        .map(|bits| {
            (0..bits.ilog2())
                .map(|i| {
                    if bits & (1 << i) == 0 {
                        String::new()
                    } else {
                        "tea".into()
                    }
                })
                .collect()
        })
        .collect();
    for a in &pages {
        for b in &pages {
            assert_eq!(sparse_matches(a, b).unwrap(), lcs(a, b), "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn a_bulk_deletion_does_not_latch_onto_blank_lines_in_the_deleted_block() {
    let a: Vec<String> = (1..=10_000)
        .flat_map(|i| [format!("day {i}"), String::new()])
        .collect();
    for removed in [63, 64, 65, 400] {
        let start = 4 + removed % 2;
        let mut b = a.clone();
        b.drain(start..start + removed);
        let matches = lcs(&a, &b);
        let reverse = lcs(&b, &a);
        assert_eq!(matches.len(), b.len());
        assert_eq!(reverse.len(), b.len());
        for j in 0..b.len() {
            let i = if j < start { j } else { j + removed };
            assert_eq!(matches[j], (i, j));
            assert_eq!(reverse[j], (j, i));
        }
    }
}

#[test]
fn bulk_edits_keep_the_second_of_two_equal_lines_on_its_own_object() {
    let a: Vec<_> = (0..200)
        .flat_map(|i| [format!("day {i}"), "fare = 3".into(), "fare = 3".into()])
        .collect();
    let mut b = a.clone();
    for (i, row) in b.iter_mut().enumerate().skip(1).step_by(3) {
        *row = format!("fare = {i} + 4");
    }
    let expected: Vec<_> = (0..a.len())
        .filter(|i| i % 3 != 1)
        .map(|i| (i, i))
        .collect();
    assert_eq!(lcs(&a, &b), expected);
}
