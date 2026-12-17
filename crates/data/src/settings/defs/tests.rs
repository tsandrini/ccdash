use super::*;
use crate::settings::definition;

#[test]
fn templates_are_a_name_and_a_text_each() {
    let take = |value: Value| definition("composer.templates").unwrap().take(value);
    assert_eq!(
        take(
            json!([{"name": " Review ", "text": "Look at\nthe diff."}, {"name": "", "text": " "}])
        ),
        Ok(json!([{"name": "Review", "text": "Look at\nthe diff."}]))
    );
    for bad in [
        json!("x"),
        json!([{"name": "a"}]),
        json!([{"name": "a", "text": "b", "more": 1}]),
        json!([{"name": "n".repeat(61), "text": "b"}]),
    ] {
        assert!(take(bad).is_err());
    }
    let many: Vec<Value> = (0..51)
        .map(|i| json!({"name": i.to_string(), "text": "t"}))
        .collect();
    assert!(take(Value::Array(many)).unwrap_err().contains("most 50"));
}

#[test]
fn the_graph_s_physics_stay_within_their_sliders() {
    let take = |value: Value| definition("graph.physics").unwrap().take(value);
    let fine = json!({"repulsion": 200, "distance": 5.5, "gravity": 0.3});
    assert_eq!(take(fine.clone()), Ok(fine));
    for bad in [
        json!({"repulsion": 201, "distance": 30, "gravity": 0.05}),
        json!({"repulsion": 40, "distance": 30, "gravity": -0.1}),
        json!({"repulsion": 40, "distance": 30}),
        json!({"repulsion": "40", "distance": 30, "gravity": 0.05}),
        json!([40, 30, 0.05]),
    ] {
        assert!(take(bad).is_err());
    }
}

#[test]
fn hop_keys_are_each_once_and_two_at_least() {
    let take = |value: Value| definition("composer.hop_keys").unwrap().take(value);
    assert_eq!(take(json!("as df a")), Ok(json!("asdf")));
    assert!(take(json!("a")).is_err() && take(json!("aa")).is_err());
}
