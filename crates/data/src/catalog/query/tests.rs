use super::*;

#[test]
fn search_terms() {
    assert_eq!(terms("nix flake"), ["\"nix\"*", "\"flake\"*"]);
    assert_eq!(
        terms("a \"exact phrase\" x-y"),
        ["\"a\"", "\"exact phrase\"", "\"x\"", "\"y\""]
    );
    assert!(terms("  ** \"\" ").is_empty());
    assert_eq!(terms("žluťoučký"), ["\"žluťoučký\"*"]);
}

#[test]
fn keys() {
    assert_eq!(key_of(Some("w"), Some("p")), "w/p");
    assert_eq!(key_of(Some("w"), None), "w/");
    assert_eq!(key_of(None, Some("p")), OUTSIDE);
}
