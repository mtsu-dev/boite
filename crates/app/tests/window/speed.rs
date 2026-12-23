//! How long a frame takes, in what a person does all day. A measure and not a check, to run alone:
//! `cargo test --release -p boite-app -p boite-cli speed -- --ignored --nocapture`

use super::{Core, Window};
use api::{
    ThreadId,
    threads::{Thread, ThreadStatus},
    turns::{self, StartParams},
};
use egui::{Key, accesskit::Role};
use egui_kittest::kittest::Queryable;
use std::time::{Duration, Instant};

const TURNS: usize = 300;
const ANSWER: &str = "/think The stations first.\n/tool read\n/tool count\n## What changes\n\nThe map reads **forty stations** \
and shows *thirty-eight*, see `src/app.ts`.\n\n1. The page waits for the map.\n2. A closed station stays grey.\n\n\
| Station | Racks |\n| --- | ---: |\n| North | 24 |\n| Quay | 31 |\n\n```ts\nexport function open(all: Station[]) {\n  \
return all.filter((one) => one.racks > 0);\n}\n```\n\nThe hours come from the city, and not from us.";

impl Core {
    /// Says it in a conversation, and waits for the end of the answer.
    fn goes_on(&self, thread: ThreadId, prompt: &str) {
        let params = serde_json::json!({ "threadId": thread, "prompt": prompt });
        let params: StartParams = serde_json::from_value(params).unwrap();
        self.runtime.block_on(self.client.call::<turns::Start>(&params)).unwrap();
        self.rests(thread);
    }

    fn rests(&self, id: ThreadId) {
        let runs = |thread: &Thread| thread.id == id && thread.status != ThreadStatus::Idle;
        while self.threads().iter().any(runs) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// What this thread had of a processor, in steps of a tick (4 ms here): enough to tell a slow frame from one that waited
/// for the machine, and too coarse for a median.
fn worked() -> Duration {
    let read = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap_or_default();
    Duration::from_nanos(read.split(' ').next().and_then(|spent| spent.parse().ok()).unwrap_or_default())
}

/// A frame, with the shapes that the graphics card is given.
fn frame(window: &mut Window, taken: &mut Vec<Duration>) {
    let start = worked();
    window.harness.step();
    let output = window.harness.output();
    let shapes = window.harness.ctx.tessellate(output.shapes.clone(), output.pixels_per_point);
    taken.push(worked() - start);
    drop(shapes);
}

fn told(what: &str, mut taken: Vec<Duration>) {
    taken.sort();
    let at = |share: usize| taken[(taken.len() - 1) * share / 100].as_secs_f64() * 1000.0;
    let slow = taken.iter().filter(|taken| taken.as_millis() >= 8).count();
    let (count, middle, high, most) = (taken.len(), at(50), at(99), at(100));
    println!("{what}: {count} frames, median {middle:.2} ms, 99% {high:.2} ms, longest {most:.2} ms, {slow} over 8 ms");
}

#[test]
#[ignore = "a measure, not a check"]
fn speed() {
    let Some(core) = Core::paced("speed", 0) else { return };
    let long = core.conversation("The long one", ANSWER);
    core.rests(long);
    (1..TURNS).for_each(|_| core.goes_on(long, ANSWER));

    let start = Instant::now();
    let mut window = core.window();
    window.see("The long one");
    println!("start to the list: {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);

    let (start, mut taken) = (Instant::now(), Vec::new());
    window.harness.get_by_role_and_label(Role::Button, "The long one").click();
    while window.harness.query_all_by_label_contains("The hours come from the city").next().is_none() {
        frame(&mut window, &mut taken);
    }
    println!("{TURNS} turns, press to the last answer: {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
    told("  opening", taken);

    let mut taken = Vec::new();
    for _ in 0..200 {
        window.harness.get_by_role(Role::MultilineTextInput).type_text("a");
        frame(&mut window, &mut taken);
    }
    told("a letter", taken);

    let mut taken = Vec::new();
    for _ in 0..1500 {
        window.harness.key_press(Key::PageUp);
        frame(&mut window, &mut taken);
    }
    told("a page up", taken);

    let slow = format!("/slow 20\n{}", "The stations of the centre are counted one after the other. ".repeat(300));
    for nth in 0..10 {
        core.conversation(&format!("At work {nth}"), &slow);
    }
    window.click("At work 3");
    let (start, mut taken) = (Instant::now(), Vec::new());
    while start.elapsed() < Duration::from_secs(10) {
        if window.woken.recv_timeout(Duration::from_millis(100)).is_ok() {
            window.woken.try_iter().for_each(drop);
            frame(&mut window, &mut taken);
        }
    }
    told("ten at work, for 10 s", taken);
}
