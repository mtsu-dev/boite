//! How long the worst diagrams take that are still drawn. A measure and not a check, to run alone:
//! `cargo test --release -p boite-app --lib speed_of_a_diagram -- --ignored --nocapture`

use super::*;
use crate::{theme::Theme, words::Words};
use std::fmt::Write as _;
use web_time::Instant;

/// A line of steps, and the first one that leads to each of the others too.
pub fn fan(steps: usize, link: &str) -> String {
    let mut text = String::from("graph TD\n");
    (1..steps).for_each(|at| writeln!(text, "n{} {link} n{at}", at - 1).unwrap());
    (2..steps).for_each(|at| writeln!(text, "n0 {link} n{at}").unwrap());
    text
}

/// Everything of some that leads to everything of as many others.
pub fn crossed(count: usize) -> String {
    let side =
        |name: &str| (0..count).map(|at| format!("{name}{at}[Step {at} of {name}]")).collect::<Vec<_>>().join(" & ");
    format!("graph TD\n{} --> {}", side("a"), side("b"))
}

fn wide() -> String {
    let rows = (1..200).map(|at| format!("n0[The first] -->|goes on to {at}| n{at}[Step number {at}]\n"));
    format!("graph LR\n{}", rows.collect::<String>())
}

fn talk() -> String {
    let rows = (0..295).map(|at| format!("P{}->>P{}: what is said for the {at}th time\n", at % 30, at * 7 % 30));
    format!("sequenceDiagram\n{}", rows.collect::<String>())
}

/// Fifty groups, by ten in one another, and a way from each step to those of the other groups.
fn grouped() -> String {
    let mut text = String::from("graph LR\n");
    for nest in 0..5 {
        (0..10).for_each(|at| writeln!(text, "subgraph g{nest}x{at} [Group {at}]\nn{nest}x{at}[Step {at}]").unwrap());
        text.push_str(&"end\n".repeat(10));
    }
    let ways = (0..390).map(|at| format!("n{}x{} -.->|{at}| n{}x{}\n", at % 5, at % 10, at * 3 % 5, at * 7 % 10));
    text + &ways.collect::<String>()
}

/// All at its limits: 200 steps in 60 groups, twelve in one another, and 400 ways, with words on each.
fn full() -> String {
    let mut text = String::from("graph LR\n");
    for at in 0..200 {
        if at % 40 < 36 && at % 3 == 0 {
            writeln!(text, "subgraph g{at} [What the group {at} is about]").unwrap();
        }
        writeln!(text, "n{at}[The step {at} of a flow that says all it does at once]").unwrap();
        if at % 40 == 39 {
            text.push_str(&"end\n".repeat(12));
        }
    }
    for at in 0..200 {
        for to in [at + 1, at + 3] {
            writeln!(text, "n{at} -.->|goes on to {to} when it may do so today| n{}", to % 200).unwrap();
        }
    }
    text
}

/// Dotted lines between two who are far apart, for what one says is long.
fn far() -> String {
    let rows = (0..290).map(|_| "A-->>B: so\n");
    format!("sequenceDiagram\nA->>B: {}\n{}", "long ".repeat(9_000), rows.collect::<String>())
}

/// Tags that nobody closed.
fn signs() -> String {
    format!("graph TD\nA[\"{}\"]", "<&".repeat(24_000))
}

#[test]
#[ignore = "a measure, not a check"]
fn speed_of_a_diagram() {
    let ctx = egui::Context::default();
    Theme::install(&ctx);
    let cases = [
        ("20 to 20", crossed(20)),
        ("one to 199, with labels", wide()),
        ("a talk of 295", talk()),
        ("a line of 50, and a fan", fan(50, "-->")),
        ("a line of 100, and a fan", fan(100, "-->")),
        ("a line of 200, and a fan", fan(200, "-->")),
        ("the same, six ranks a step", fan(200, "------->")),
        ("a line of 80, and a fan", fan(80, "-->")),
        ("groups in groups", grouped()),
        ("a talk with far ends", far()),
        ("a label of signs", signs()),
        ("150 to 150, on one line", crossed(150)),
        ("all at its limits", full()),
    ];
    // Each in a program of its own, when one of them is asked for by its number.
    let one = std::env::var("CASE").ok().and_then(|case| case.parse().ok());
    for (_, (name, source)) in cases.into_iter().enumerate().filter(|(at, _)| one.is_none_or(|one: usize| one == *at)) {
        let mut frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let set = Setter { ctx: ui.ctx(), theme: &Theme::of(ui.ctx()), words: Words::of("en") };
            let start = Instant::now();
            let whole = sized(&set, &source, 1.0).map(|sheet| sheet.size);
            let one = start.elapsed();
            println!("{name}: once {:.1} ms, {whole:?}", one.as_secs_f64() * 1000.0);
            let start = Instant::now();
            let drawn = draw(&set, &source, 640.0).map(|sheet| sheet.size);
            println!("{name}: in a column {:.1} ms, {drawn:?}", start.elapsed().as_secs_f64() * 1000.0);
        });
        frame.textures_delta.clear();
    }
}
