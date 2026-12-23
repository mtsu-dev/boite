use super::*;

#[test]
fn what_is_added_to_a_turn_comes_after_what_began_it() {
    let db = Db::empty();
    let say = |turn: TurnId, role: &str, label: Option<&str>| {
        let row = "INSERT INTO messages (data)
                   VALUES (json_object('id', ?1, 'turnId', ?2, 'role', ?3)) RETURNING seq";
        let message = db.one::<i64>(row, (MessageId::new(), turn, role)).unwrap().unwrap();
        let part = "INSERT INTO parts (message, idx, head)
                    VALUES (?1, 0, json_object('type', 'text', 'text', '', 'displayText', ?2)) RETURNING seq";
        db.one::<i64>(part, (message, label)).unwrap();
        message
    };
    let (asked, resumed) = (TurnId::new(), TurnId::new());
    say(asked, "user", None);
    say(resumed, "system", Some("Resumed after a crash"));
    say(asked, "assistant", None);
    let more = [asked, resumed].map(|turn| vec![say(turn, "user", None), say(turn, "system", Some(letters::LABEL))]);
    say(asked, "system", None);
    assert_eq!([asked, resumed].map(|turn| added(&db, turn).unwrap()), more);
}
