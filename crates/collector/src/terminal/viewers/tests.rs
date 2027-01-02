use super::*;

/// Names, with `*` after the one that sizes the shell.
fn on(place: &mut Place) -> Vec<String> {
    place
        .viewers()
        .into_iter()
        .map(|v| v.name + if v.sizes { "*" } else { "" })
        .collect()
}

fn changed(place: &Place) -> bool {
    place.changes.has_changed().unwrap()
}

#[test]
fn the_browser_a_shell_is_used_from_sizes_it() {
    let viewers = Arc::new(Viewers::default());
    // alone, asked or not
    let mut desk = viewers.join("s", "desk", false);
    assert!(desk.sizes());
    assert_eq!(on(&mut desk), ["desk*"]);

    // one that only came back leaves the size where it is
    let mut phone = viewers.join("s", "phone", false);
    assert!(desk.sizes() && !phone.sizes());
    assert!(changed(&desk));
    assert_eq!(on(&mut desk), ["desk*", "phone"]);
    assert!(!changed(&desk));
    assert!(phone.viewers().iter().any(|v| v.you && v.name == "phone"));

    phone.take();
    assert!(phone.sizes() && !desk.sizes());
    assert!(changed(&desk));
    assert_eq!(on(&mut desk), ["phone*", "desk"]);
    // again: nothing to tell
    phone.take();
    assert!(!changed(&desk));

    // one that is opened to be used
    let laptop = viewers.join("s", "laptop", true);
    assert!(laptop.sizes());
    // and when it goes, the one before it
    drop(laptop);
    assert!(phone.sizes());
    drop(phone);
    assert!(desk.sizes());
    assert_eq!(on(&mut desk), ["desk*"]);
}

#[test]
fn shells_are_apart_and_forgotten_with_their_last_browser() {
    let viewers = Arc::new(Viewers::default());
    let one = viewers.join("one", "desk", true);
    let two = viewers.join("two", "phone", true);
    assert!(one.sizes() && two.sizes());

    viewers.ending("one", Some(Ended::Idle));
    assert_eq!(one.ending(), Some(Ended::Idle));
    assert_eq!(two.ending(), None);
    viewers.ending("one", None);
    assert_eq!(one.ending(), None);

    viewers.ending("two", Some(Ended::Killed));
    drop((one, two));
    assert!(viewers.shells.lock().unwrap().is_empty());
    // a shell nobody is on
    viewers.ending("one", Some(Ended::Idle));
    assert_eq!(viewers.join("two", "desk", false).ending(), None);
}
