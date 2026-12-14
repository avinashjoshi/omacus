//! `cargo run --release --example recalculate -- 31 > native.csv`
//! `target/release/examples/recalculate --json | node tests/recalculate.mjs 31 > wasm.csv`

use std::sync::mpsc;
use std::time::{Duration, Instant};

use omacus_engine::{Engine, Kind, LineResult, Rates, Sheet, monotonic_ms, xref::Page};
use serde_json::json;

#[path = "../src/calc.rs"]
mod calc;

fn workloads() -> Vec<(&'static str, Vec<Page>)> {
    let trip = "# Trip\nnights = 3\nroom = $95\nroom * nights\n$24 + 10%\ntotal\nprev / 2";
    let mut invoices = Vec::new();
    for week in 1..=64 {
        invoices.push(format!(
            "# Week {week}\n{} * $35\n${} + 10%\n${}\n$24 * 3\ntotal\nprev in EUR\n",
            8 + week % 9,
            25 + week,
            14 + week % 7
        ));
    }
    let mut ledger = vec!["balance0 = 12000".to_string()];
    for i in 1..=160 {
        ledger.push(format!("balance{i} = balance{} - {}", i - 1, 10 + i % 69));
    }
    let mut linked = vec![
        Page::new(
            "plan",
            "Plan",
            "budget = @quarter.budget\nbudget / 3\nprev - @fees.cost\nprev / 4\nprev * 2",
        ),
        Page::new("quarter", "Quarter", "budget = @month.net * 3"),
        Page::new("month", "Month", "net = @sales.gross - @fees.cost"),
        Page::new("sales", "Sales", "gross = $3400"),
        Page::new("fees", "Fees", "cost = $85"),
    ];
    for i in 0..8 {
        linked.push(Page::new(&format!("trip{i}"), "Trip", trip));
    }
    vec![
        ("small", vec![Page::new("trip", "Trip", trip)]),
        (
            "long",
            vec![Page::new("work", "Work", invoices.join("\n").trim_end())],
        ),
        (
            "chain",
            vec![Page::new("ledger", "Ledger", &ledger.join("\n"))],
        ),
        ("linked", linked),
    ]
}

fn edits(mut pages: Vec<Page>) -> Vec<(&'static str, Vec<Page>)> {
    let mut edits = vec![("open", pages.clone())];
    for (step, pct) in [("tail", 100), ("middle", 50), ("start", 0)] {
        let mut lines: Vec<_> = pages[0].text.split('\n').map(str::to_owned).collect();
        let index = (lines.len() - 1) * pct / 100;
        let line = lines[index..]
            .iter_mut()
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .unwrap();
        line.push_str(" + 1");
        pages[0].text = lines.join("\n");
        edits.push((step, pages.clone()));
    }
    if pages.len() > 1 {
        pages[3].text = "gross = $3800".into();
        edits.push(("source", pages));
    }
    edits
}

fn calculate(
    worker: &calc::Calculator,
    rx: &mpsc::Receiver<()>,
    pages: &[Page],
) -> Vec<LineResult> {
    let page = &pages[0];
    worker.request_with(&page.handle, &page.handle, &page.text, pages);
    loop {
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        if let Some(done) = worker.take().filter(|d| d.complete) {
            assert_eq!(done.sheet, page.handle);
            assert_eq!(done.text, page.text);
            return done.results;
        }
    }
}

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_else(|| "31".into());
    if arg == "--json" {
        for (name, pages) in workloads() {
            for (step, pages) in edits(pages) {
                let inputs: Vec<_> = pages
                    .iter()
                    .map(|p| {
                        json!({
                            "handle": p.handle, "title": p.title, "text": p.text
                        })
                    })
                    .collect();
                println!("{}", json!({"name":name, "step":step, "pages":inputs}));
            }
        }
        return;
    }
    let samples: usize = arg.parse().unwrap();
    let engine = Engine::new(Rates::fixed(&[("USD", 1.), ("EUR", 0.9)])).with_clock(monotonic_ms);
    println!("sample,runner,sheet,step,ms,lines,last");
    for (name, pages) in workloads() {
        let steps = edits(pages);
        for sample in 0..samples + 3 {
            let (tx, rx) = mpsc::channel();
            let worker = calc::Calculator::new(engine.clone(), move || tx.send(()).unwrap());
            calculate(&worker, &rx, &[Page::new("warm", "", "1 + 1")]);
            let mut sheet = Sheet::default();
            for (step, pages) in &steps {
                let text = &pages[0].text;
                let record = |runner: &str, start: Instant, results: &[LineResult]| {
                    let ms = start.elapsed().as_secs_f64() * 1000.;
                    assert_eq!(results.len(), text.split('\n').count());
                    assert!(
                        results.iter().all(|r| r.kind != Kind::Error),
                        "{name}: {results:?}"
                    );
                    if sample >= 3 {
                        let last = &results.last().unwrap().display;
                        println!(
                            "{},{runner},{name},{step},{ms:.6},{},\"{last}\"",
                            sample - 2,
                            results.len()
                        );
                    }
                };
                if pages.len() == 1 {
                    if *step == "open" {
                        record("document", Instant::now(), &engine.eval_document(text));
                    }
                    record(
                        "sheet",
                        Instant::now(),
                        &engine.eval_sheet(text, &mut sheet),
                    );
                }
                record("worker", Instant::now(), &calculate(&worker, &rx, pages));
            }
        }
    }
}
