use super::*;

#[test]
fn codes_are_resource_action_and_no_two_alike() {
    let mut seen = BTreeSet::new();
    for p in Permission::ALL {
        let (resource, action) = p.code().split_once(':').expect("resource:action");
        assert!(
            !resource.is_empty()
                && !action.is_empty()
                && p.code().chars().all(|c| c.is_ascii_lowercase() || c == ':'),
            "{p}"
        );
        assert!(seen.insert(p.code()), "{p} twice");
        assert_eq!(Permission::parse(p.code()), Some(*p));
        assert_eq!(
            serde_json::to_value(p).unwrap(),
            serde_json::Value::from(p.code())
        );
        assert!(!p.description().is_empty());
    }
    assert_eq!(Permission::parse("sessions:fly"), None);
}

#[test]
fn presets_follow_the_codes() {
    assert_eq!(Preset::Owner.codes(), Permission::ALL);
    let read_only = Preset::ReadOnly.codes();
    assert!(!read_only.is_empty());
    for p in Permission::ALL {
        assert_eq!(read_only.contains(p), p.code().ends_with(":read"), "{p}");
    }
    // what a read-only token must never hold, whatever is added
    for p in [
        Permission::PrivateView,
        Permission::PushManage,
        Permission::DevicesManage,
        Permission::SessionsReply,
    ] {
        assert!(!Preset::ReadOnly.holds(p), "{p}");
    }
    // an observer is a read-only token that is told: the reads and the notifications,
    // and nothing a notification's button could do
    let observer = Preset::Observer.codes();
    for p in Permission::ALL {
        assert_eq!(
            observer.contains(p),
            p.reads() || *p == Permission::PushManage,
            "{p}"
        );
    }
    for p in [
        Permission::SessionsAnswer,
        Permission::SessionsReply,
        Permission::SessionsStop,
        Permission::PrivateView,
        Permission::DevicesManage,
    ] {
        assert!(!Preset::Observer.holds(p), "{p}");
    }
    // NOTE: no observer could be trusted with notifications if they came to more
    assert_eq!(Permission::PushManage.hint(), None);
    for preset in Preset::ALL {
        assert_eq!(Preset::parse(preset.name()), Some(preset));
        assert_eq!(
            serde_json::to_value(preset).unwrap(),
            serde_json::Value::from(preset.name())
        );
    }
    assert_eq!(Preset::parse("root"), None);
}

#[test]
fn a_grant_hands_out_only_what_it_holds() {
    use Permission::{DevicesManage, NotesRead, SessionsRead, SessionsReply};
    let own = Grant::of([DevicesManage, SessionsRead, NotesRead]);
    assert!(own.holds(SessionsRead) && !own.holds(SessionsReply));
    assert_eq!(own.preset(), None);
    assert_eq!(own.codes(), [SessionsRead, NotesRead, DevicesManage]);
    assert!(
        own.lacks_of(&Grant::of([SessionsRead, NotesRead]))
            .is_empty()
    );
    assert_eq!(
        own.lacks_of(&Grant::of([SessionsRead, SessionsReply])),
        [SessionsReply]
    );
    // a preset only with every one of its codes
    assert!(!own.lacks_of(&Grant::Preset(Preset::ReadOnly)).is_empty());
    assert!(!own.lacks_of(&Grant::OWNER).is_empty());
    let reads = Grant::of(Preset::ReadOnly.codes());
    assert!(reads.lacks_of(&Grant::Preset(Preset::ReadOnly)).is_empty());
    assert!(Grant::OWNER.lacks_of(&own).is_empty());
    assert!(Grant::OWNER.lacks_of(&Grant::OWNER).is_empty());
    assert_eq!(Grant::OWNER.preset(), Some(Preset::Owner));
}

#[test]
fn a_refusal_names_what_is_missing() {
    let denied = Denied::new(
        "this key",
        "do that",
        vec![Permission::SessionsStop],
        vec![Permission::SessionsStop],
    );
    assert_eq!(
        serde_json::to_value(&denied).unwrap(),
        serde_json::json!({
            "message": "this key may not do that: missing sessions:stop",
            "required": ["sessions:stop"],
            "missing": ["sessions:stop"],
        })
    );
}
