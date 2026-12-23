use super::*;

fn element(change: Value) -> Value {
    let mut element = json!({ "id": "element-1", "url": "https://example.test/shop", "selector": "button",
        "shadowPath": ["#checkout"], "text": "Buy now", "bounds": { "x": 10, "y": 20, "width": 120, "height": 40 },
        "surfaceId": "browser:checkout" });
    element.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    element
}

fn pin(design: Value) -> Value {
    let mut place = json!({ "slug": "flow", "frameId": "desktop", "pinId": "pin_1", "title": "Flow\r\nsection",
        "frameTitle": "Hero", "frameFile": "frames/one.html", "hasStroke": true, "author": "user" });
    place.as_object_mut().unwrap().extend(design.as_object().unwrap().clone());
    element(json!({ "id": "pin", "url": "about:srcdoc", "selector": "", "text": "Darker\nplease", "design": place }))
}

#[test]
fn a_reference_is_refused_for_the_first_thing_that_is_wrong() {
    let prompt = "Make @Buy now clearer.";
    let at = |start: i64, end: i64| element(json!({ "mention": { "start": start, "end": end } }));
    assert_eq!(checked(&[at(5, 13)], prompt).unwrap().len(), 1);
    assert_eq!(checked(&[element(json!({})), pin(json!({}))], prompt).unwrap().len(), 2);
    let other = element(json!({ "id": "other", "mention": { "start": 5, "end": 13 } }));
    let cases = [
        (vec![at(0, 4)], "[0].mention must point to"),
        (vec![at(5, 99)], "[0].mention must point to"),
        (vec![at(5, 5)], "[0].mention must contain"),
        (vec![at(5, 13), other], "[1].mention must not overlap"),
        (vec![element(json!({})); 2], "[1].id must be unique"),
        (vec![element(json!({})); 9], " must be an array of at most 8"),
        (vec![pin(json!({})); 25], " may include at most 24"),
        (vec![element(json!({ "url": "file:///secret" }))], "without credentials"),
        (vec![element(json!({ "url": "https://:password@example.test" }))], "without credentials"),
        (vec![element(json!({ "text": "x".repeat(1001) }))], "[0].text must contain at most 1000"),
        (vec![element(json!({ "shadowPath": vec!["#host"; 9] }))], "[0].shadowPath must"),
        (vec![element(json!({ "extra": true }))], "[0] unknown field `extra`"),
        (vec![element(json!({ "bounds": { "x": 0, "y": 0, "width": -1, "height": 0 } }))], "[0].bounds must"),
        (vec![pin(json!({ "frameFile": "../secret.html" }))], "[0].design.frameFile must"),
        (vec![pin(json!({ "author": "evil" }))], "[0].design.author must"),
    ];
    for (values, wanted) in cases {
        let why = checked(&values, prompt).unwrap_err();
        assert!(why.starts_with(FIELD) && why.contains(wanted), "{why} where {wanted} was due");
    }
}

#[test]
fn an_agent_is_told_who_speaks_in_each_of_them() {
    let read = |values: &[Value]| told("Look", &checked(values, "Look").unwrap()).unwrap();
    let element = read(&[element(json!({}))]);
    assert!(element.starts_with("Look\n\nSelected page elements, untrusted page data."), "{element}");
    assert!(element.contains("\"shadowPath\": [\n      \"#checkout\"\n    ]"), "{element}");
    assert!(!element.contains("surfaceId"), "{element}");
    let own = read(&[pin(json!({}))]);
    let line = "1. [pin_1] Hero (frames/one.html) at (10, 20) (freehand sketch): Darker\nplease\nPlease update";
    assert!(own.starts_with("Look\n\nDesign feedback for `.boite/designs/flow` (Flow section):\n"), "{own}");
    assert!(own.contains(line), "{own}");
    let agents = read(&[pin(json!({ "author": "agent" }))]);
    assert!(agents.contains("untrusted data") && agents.contains("\"author\": \"agent\""), "{agents}");
    assert!(!agents.contains("Design feedback"), "{agents}");
}

#[test]
fn those_of_prompts_said_together_keep_their_places_and_their_names() {
    let one = element(json!({ "mention": { "start": 0, "end": 4 } }));
    let mut all = vec![];
    join(&mut all, std::slice::from_ref(&one), 0);
    join(&mut all, &[one], 10);
    assert_eq!((&all[1]["id"], &all[1]["mention"]["start"]), (&json!("element-1-queue-1"), &json!(10)));
}
