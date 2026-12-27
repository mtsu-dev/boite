//! How long a frame of a long workflow takes. A measure and not a check, to run alone:
//! `cargo test --release -p boite-app --lib two_hundred -- --ignored --nocapture`

use super::Graph;
use crate::{
    app::{HOME, Machines, Shown, View},
    sheet::{Setter, Sheet},
    store::Store,
    theme::Theme,
    words::Words,
};
use api::{
    RunId, ThreadId, Time,
    turns::Usage,
    workflows::{Run, StepStatus},
};
use egui::{Context, Event, Modifiers, MouseWheelSource, MouseWheelUnit, RawInput, Rect, TouchPhase, pos2, vec2};
use serde_json::json;
use std::time::Instant;

/// Four steps in each of its phases, and one phase in ten done again.
fn long(steps: usize) -> Run {
    let id = |step: usize| format!("step-{step}");
    let after = |step: usize| (0..4).filter(|_| step >= 4).map(|by| id(step / 4 * 4 - 4 + by)).collect::<Vec<_>>();
    let status = |step: usize| if step < 80 { "done" } else { "waiting" };
    let nodes: Vec<_> = (0..steps)
        .map(|step| {
            json!({ "id": id(step), "title": format!("Read the part number {step} of the plan, and what it changes"),
                "after": after(step), "status": status(step), "instances": [] })
        })
        .collect();
    let repeat = |step: usize| {
        (step % 40 == 39).then(|| json!({ "from": id(step - 8), "until": { "path": "a", "empty": true }, "max": 3 }))
    };
    let steps: Vec<_> =
        (0..steps).map(|step| json!({ "id": id(step), "task": "Read it", "repeat": repeat(step) })).collect();
    serde_json::from_value(json!({
        "id": RunId::new(), "rootThreadId": ThreadId::new(), "name": "Long", "status": "running",
        "plan": { "name": "Long", "steps": steps }, "nodes": nodes,
        "limits": { "maxConcurrent": 1, "maxSteps": 1 }, "launchedBy": "user", "delivered": false,
        "usage": serde_json::to_value(Usage::default()).unwrap(), "createdAt": 0, "updatedAt": 0,
    }))
    .unwrap()
}

/// Draws it once with these events, and says how many milliseconds that took, shapes made into triangles included.
fn frame(ctx: &Context, graph: &mut Graph, (run, revision): (&Run, u64), nth: usize, events: Vec<Event>) -> f64 {
    let store = Store::default();
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(560.0, 900.0))),
        time: Some(nth as f64 / 60.0),
        events,
        ..RawInput::default()
    };
    let start = Instant::now();
    let output = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx().clone();
        let set = &Setter { ctx: &ctx, theme: &Theme::of(&ctx), words: Words::of("en") };
        let (shown, machines) = (Shown::Thread(run.root_thread_id), Machines::alone(&store));
        let view = View { set, store: &store, shown, seat: HOME, machines };
        graph.show(ui, &view, (run, revision, &[]), &Sheet::default(), &mut Vec::new());
    });
    let shapes = ctx.tessellate(output.shapes, output.pixels_per_point);
    let took = start.elapsed().as_secs_f64() * 1000.0;
    drop(shapes);
    took
}

fn told(what: &str, mut taken: Vec<f64>) {
    taken.sort_by(f64::total_cmp);
    let mean = taken.iter().sum::<f64>() / taken.len() as f64;
    let at = |share: usize| taken[(taken.len() - 1) * share / 100];
    println!("{what}: {} frames, mean {mean:.2} ms, 99% {:.2} ms, longest {:.2} ms", taken.len(), at(99), at(100));
}

#[test]
#[ignore = "a measure, not a check"]
fn a_workflow_of_two_hundred_steps() {
    let ctx = Context::default();
    Theme::install(&ctx);
    let (mut run, mut graph, mut nth, mut far) = (long(200), Graph::default(), 0, 0.0_f32);
    let mut draw = |run: &Run, revision: u64, events: Vec<Event>| {
        nth += 1;
        let took = frame(&ctx, &mut graph, (run, revision), nth, events);
        far = far.max(graph.seen.max);
        took
    };
    println!("first frame: {:.2} ms", draw(&run, 0, Vec::new()));
    let over = || Event::PointerMoved(pos2(200.0, 400.0));
    for _ in 0..20 {
        draw(&run, 0, vec![over()]);
    }

    let wheel = |by: f32| Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        source: MouseWheelSource::Wheel,
        delta: vec2(0.0, by),
        phase: TouchPhase::Move,
        modifiers: Modifiers::NONE,
    };
    let passes = |by: f32| (0..400).map(move |_| by);
    let first = passes(-30.0).map(|by| draw(&run, 0, vec![wheel(by)])).collect();
    told("scrolling, each step for the first time", first);
    told("scrolling back", passes(30.0).map(|by| draw(&run, 0, vec![wheel(by)])).collect());
    let zooms = (0..400).map(|nth| draw(&run, 0, vec![Event::Zoom(if nth / 20 % 2 == 0 { 1.08 } else { 1.0 / 1.08 })]));
    told("zooming", zooms.collect());
    let news = (80..200).map(|step| {
        run.nodes[step].status = StepStatus::Running;
        run.nodes[step].started_at = Some(Time::now());
        draw(&run, step as u64, Vec::new())
    });
    told("a step that starts", news.collect());
    println!("the last thing in view: {far} of {}", graph.laid.tall);
}
