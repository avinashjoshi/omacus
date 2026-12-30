use omacus_engine::{Engine, Kind, Rates, Sheet, rewrite};

fn engine() -> Engine {
    Engine::new(Rates::fixed(&[("USD", 1.0), ("EUR", 0.8)]))
}

#[test]
fn a_long_list_keeps_one_copy_of_each_argument() {
    for (name, expected) in [("min", "-8"), ("max", "99")] {
        let line = format!("{name}(price, 3, 8, 1, 5, 4, 7, 2, 9, 6)");
        let rewritten = rewrite(&line, None, &Default::default());
        assert_eq!(rewritten.matches("price").count(), 1);
        let numbers = (0..100)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let page = format!("price = -8\n{name}(price, {numbers})");
        assert_eq!(engine().eval_document(&page)[1].display, expected);
    }
}

#[test]
fn editing_min_and_max_lists_keeps_calculating() {
    let engine = engine();
    let mut sheet = Sheet::default();
    for (line, expected) in [
        ("max(3, 8, 6, 2, 7)", "8"),
        ("max(3, 8, 6, 2, 7, 4, 9)", "9"),
        ("max(3, 8, 6, 2, 7, 4, 9, 5, 1, 12)", "12"),
        ("min(3, 8, 6, 2, 7, 4, 9, 5, -1, 12)", "-1"),
        ("40 + 2", "42"),
    ] {
        let answer = &engine.eval_sheet(line, &mut sheet)[0];
        assert_eq!(answer.display, expected, "{line}: {:?}", answer.note);
        assert!(!answer.stale);
    }
}

#[test]
fn extrema_keep_the_units_and_exact_values_of_subexpressions() {
    let engine = engine();
    for (input, expected) in [
        ("batch = max(1/3, 0.3, 0.2)\nbatch * 3", "1"),
        ("min(540 cm, 3 m)", "300 cm"),
        ("max(2 m, 310 cm) in cm", "310 cm"),
        ("sum(max(-4, -9), min(-1, -3))", "-7"),
        ("min(8, MAX(1, 5), 7)", "5"),
        ("max($2k, $1,500)", "$2,000"),
        ("min($20, 13, $8)", "$8"),
        ("max(€8, $12)", "9.60 EUR"),
        ("min($2, $-3, $7)", "-$3"),
        ("Nails max($8, $2)", "$8"),
        (
            "max(9007199254740992, 9007199254740993) - 9007199254740992",
            "1",
        ),
    ] {
        assert_eq!(
            engine.eval_line(input).as_deref(),
            Some(expected),
            "{input}"
        );
    }
}

#[test]
fn extrema_keep_the_arguments_separate_from_the_surrounding_math() {
    let results = engine().eval_document(
        "max(100 + 30%, 89)\nmin(10, 15) * 8%\nmin(50 + 20%, 20 + 10%)\n\
         _term = 9\npeak = max(4, prev, _term)\nmin(8, peak, 2) + ans\n_term",
    );
    let answers: Vec<_> = results.iter().map(|r| r.display.as_str()).collect();
    assert_eq!(answers, ["130", "0.8", "22", "9", "9", "11", "9"]);
}

#[test]
fn a_bad_argument_does_not_replace_an_assignment_or_break_the_next_edit() {
    let engine = engine();
    let mut sheet = Sheet::default();
    for (arg, note) in [
        ("1/0", "Can't divide by zero"),
        ("missingBid", "Unknown name 'missingBid'"),
        ("4 kg", "Units don't match"),
        ("min(2, 1/0)", "Can't divide by zero"),
    ] {
        let text = format!("peak = 7\npeak = max(4, {arg}, 3)\npeak + 1");
        let results = engine.eval_sheet(&text, &mut sheet);
        assert_eq!(results[1].kind, Kind::Error);
        assert_eq!(results[1].note.as_deref(), Some(note));
        assert_eq!(results[2].display, "8");
    }
    let results = engine.eval_sheet("peak = 7\npeak = max(4, 9, 3)\npeak + 1", &mut sheet);
    assert_eq!(results[2].display, "10");
}
