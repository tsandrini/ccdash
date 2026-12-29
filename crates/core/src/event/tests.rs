use serde_json::{Value, json};

use super::*;

#[test]
fn an_event_is_told_by_the_word_of_its_kind() {
    let kinds: Vec<EventKind> = examples::all().iter().map(Event::kind).collect();
    assert_eq!(kinds, EventKind::ALL, "an example of every kind");
    for event in examples::all() {
        let Value::Object(tagged) = serde_json::to_value(&event).unwrap() else {
            panic!("{event:?}");
        };
        let word = event.kind().name();
        assert_eq!(tagged.keys().collect::<Vec<_>>(), [word]);
        assert!(tagged[word].is_object(), "{word}: fields by name");
        let read: Event = serde_json::from_value(tagged.into()).unwrap();
        assert_eq!(read, event);
    }
}

#[test]
fn what_is_not_there_is_left_out() {
    let call = Event::Tool(ToolCall {
        tool: "Read".into(),
        summary: "a.rs".into(),
        ms: None,
        ok: true,
        description: None,
        command: None,
        output: None,
        pictures: Vec::new(),
    });
    let bare = json!({ "tool": { "tool": "Read", "summary": "a.rs", "ok": true } });
    assert_eq!(serde_json::to_value(&call).unwrap(), bare);
    let typed = Event::Interrupted { panel: false };
    assert_eq!(
        serde_json::to_value(&typed).unwrap(),
        json!({ "interrupted": {} })
    );
}
