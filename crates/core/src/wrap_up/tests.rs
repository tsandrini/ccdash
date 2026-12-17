use super::*;

#[test]
fn the_prompt_is_told_apart_by_its_first_line() {
    assert!(PROMPT.starts_with(MARK));
    assert!(asked(PROMPT));
    assert!(asked(&format!("one more thing\n\n{PROMPT}")));
    assert!(!asked("Task is resolved."));
}
