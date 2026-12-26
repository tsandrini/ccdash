use super::*;

#[test]
fn a_directory_is_looked_at_and_made() {
    let root = std::env::temp_dir().join(format!("ccdash-directory-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let at = root.join("code/acme");
    assert_eq!(look(&at).unwrap(), DirectoryFacts::default());

    assert!(make(&at).unwrap().ends_with("acme made"));
    assert!(make(&at).unwrap_err().contains("exists already"));
    let empty = look(&at).unwrap();
    assert!(empty.exists && !empty.git && empty.directories.is_empty());

    fs::create_dir_all(at.join("shop/.git")).unwrap();
    for name in ["notes", ".cache", "with space"] {
        fs::create_dir_all(at.join(name)).unwrap();
    }
    fs::write(at.join("README.md"), "x").unwrap();
    let below = |name: &str, git| Below {
        name: name.into(),
        git,
    };
    let full = look(&at).unwrap();
    assert_eq!(
        full.directories,
        [below("notes", false), below("shop", true)],
        "what can be a project, hidden ones and files left out"
    );
    assert_eq!(full.unfit, 1, "the one with a space is counted");

    let file = look(&at.join("README.md")).unwrap();
    assert!(file.other && !file.exists);
    // NOTE: a file on the way there
    assert!(make(&at.join("README.md/x")).is_err());
    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn a_link_says_where_it_leads() {
    let root = std::env::temp_dir().join(format!("ccdash-linked-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("disk/acme/shop")).unwrap();
    let root = fs::canonicalize(&root).unwrap();
    std::os::unix::fs::symlink(root.join("disk"), root.join("code")).unwrap();
    assert_eq!(look(&root.join("disk/acme")).unwrap().real, None);
    let through = look(&root.join("code/acme")).unwrap();
    assert_eq!(
        through.real.as_deref(),
        root.join("disk/acme").to_str(),
        "the link is a directory above it"
    );
    assert_eq!(through.directories.len(), 1);
    let _ = fs::remove_dir_all(&root);
}
