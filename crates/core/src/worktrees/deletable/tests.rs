use std::fs;

use super::*;

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn what_another_user_owns_is_named_and_nothing_is_touched() {
    // SAFETY: geteuid(2) takes nothing and cannot fail
    let me = unsafe { libc::geteuid() };
    if me == 0 {
        return; // root may delete everything
    }
    let root = std::env::temp_dir().join(format!("ccdash-deletable-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for dir in ["data/pg/base", "data/empty", "cache/mod"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    fs::write(root.join("data/pg/base/1"), "row").unwrap();
    fs::write(root.join("cache/mod/a.go"), "a").unwrap();
    std::os::unix::fs::symlink("/", root.join("cache/out")).unwrap();
    for closed in ["data/pg/base", "data/empty", "cache/mod"] {
        mode(&root.join(closed), 0o555);
    }

    // as somebody else: all of it is another user's, and only what holds
    // something and is closed to them has to stay
    let stays = prepare_as(&root, me + 1).unwrap();
    let base = root.join("data/pg/base");
    let cache = root.join("cache/mod");
    assert_eq!(
        stays,
        [(cache.clone(), Why::Owner(me)), (base, Why::Owner(me))]
    );
    let said = in_words(&root, &stays);
    assert!(
        said.contains(&format!("`data/pg/base` belongs to user {me}")),
        "{said}"
    );
    let still = fs::metadata(&cache).unwrap().permissions().mode();
    assert_eq!(still & 0o777, 0o555, "a refusal opens nothing");

    // as their owner: opened, a closed one inside a closed one too
    mode(&root.join("data/pg"), 0o000);
    assert_eq!(prepare(&root).unwrap(), []);
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn many_are_counted() {
    let stays: Vec<Stays> = (0..5)
        .map(|n| (PathBuf::from(format!("/w/d{n}")), Why::Owner(0)))
        .chain([(PathBuf::from("/w/m"), Why::Mount)])
        .collect();
    let said = in_words(Path::new("/w"), &stays);
    assert!(said.starts_with("`d0` belongs to root, "), "{said}");
    assert!(said.ends_with(", 3 more"), "{said}");
    assert_eq!(
        in_words(Path::new("/w"), &stays[5..]),
        "something is mounted at `m`"
    );
}
