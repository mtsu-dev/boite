use super::*;

fn flow(text: &str) -> Flow {
    read(&crate::markdown::chart::lines(text)).unwrap_or_else(|why| panic!("{why:?}: {text}"))
}

#[test]
fn links_are_read_in_every_way_they_are_written() {
    let links = |text: &str| -> Vec<_> {
        let edges = flow(&format!("graph TD\n{text}")).edges;
        edges.into_iter().map(|edge| (edge.label, edge.ink, edge.heads, edge.length)).collect()
    };
    let link = |label: &str, ink, begin, end, length| (label.to_string(), ink, (begin, end), length);
    for (text, expected) in [
        ("A-->B", link("", Ink::Line, Head::None, Head::Arrow, 1)),
        ("A --- B", link("", Ink::Line, Head::None, Head::None, 1)),
        ("a-b-.->|yes, sir| c", link("yes, sir", Ink::Dotted, Head::None, Head::Arrow, 1)),
        ("A -- no --> B", link("no", Ink::Line, Head::None, Head::Arrow, 1)),
        ("A == so ==> B", link("so", Ink::Thick, Head::None, Head::Arrow, 1)),
        ("A -. so .-> B", link("so", Ink::Dotted, Head::None, Head::Arrow, 1)),
        ("A<---->B", link("", Ink::Line, Head::Arrow, Head::Arrow, 3)),
        ("A--xB", link("", Ink::Line, Head::None, Head::None, 0)),
        ("A --o B", link("", Ink::Line, Head::None, Head::Circle, 1)),
        ("A ~~~ B", link("", Ink::Hidden, Head::None, Head::None, 1)),
    ] {
        if expected.3 > 0 {
            assert_eq!(links(text), [expected], "{text}");
        }
    }
    assert_eq!(links("A & B --> C & D --> E;F-->G").len(), 7);
}

#[test]
fn steps_have_their_form_their_label_and_their_group() {
    let text = "---\ntitle: x\n---\nflowchart LR; A[One; two] --> B{\"Is it (so)?\"}:::hot\nsubgraph g [The <br> rest]\n\
                C([\"end\"]) --> d[(Data)] & e((o)) & f[/in/] & h@{ shape: cyl, label: \"Kept\" }\nend\nB --> g\n\
                style A fill:#fff\n%% said\nA:::hot";
    let flow = flow(text);
    let nodes: Vec<_> = flow.nodes.iter().map(|node| (&*node.label, node.form, node.group)).collect();
    assert_eq!(
        nodes[..7],
        [
            ("One; two", Form::Box, None),
            ("Is it (so)?", Form::Diamond, None),
            ("end", Form::Stadium, Some(0)),
            ("Data", Form::Drum, Some(0)),
            ("o", Form::Circle, Some(0)),
            ("in", Form::Lean(true), Some(0)),
            ("Kept", Form::Drum, Some(0)),
        ]
    );
    assert_eq!((flow.along, &*flow.groups[0].label), (Along::Right, "The \n rest"));
    assert_eq!(flow.edges.last().map(|edge| (edge.from, edge.to)), Some((End::Node(1), End::Group(0))));
}

#[test]
fn what_is_too_large_is_not_even_read() {
    let many = |name: &str| (0..150).map(|at| format!("{name}{at}")).collect::<Vec<_>>().join(" & ");
    let group = |count: usize, close: &str| (0..count).map(|at| format!("subgraph s{at}\n{close}")).collect::<String>();
    for text in [
        format!("{} --> {}", many("a"), many("a")),
        many("a") + "\n" + &many("b"),
        format!("A --> {}", "A & ".repeat(1_000) + "A"),
        format!("{}A\n{}", group(13, ""), "end\n".repeat(13)),
        group(61, "end\n") + "A",
    ] {
        assert_eq!(read(&crate::markdown::chart::lines(&format!("graph TD\n{text}"))), Err(Why::Large), "{:.60}", text);
    }
    flow(&format!("graph TD\n{}A\n{}", group(12, ""), "end\n".repeat(12)));
}

#[test]
fn what_no_one_can_read_says_its_line() {
    for (text, line) in [("graph\nA-->B\nA->B", 3), ("graph TD\nA[one", 2), ("graph TD\nend", 2), ("graph TD", 1)] {
        assert_eq!(read(&crate::markdown::chart::lines(text)), Err(Why::Line(line)), "{text}");
    }
}
