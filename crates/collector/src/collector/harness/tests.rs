use std::cell::RefCell;

use super::*;
use crate::{fsx::Scratch, harness::WantedFile};

/// A machine: a Claude directory, the workspace `acme`, and the thread's
/// desk with what it said to the hub.
struct Machine {
    dir: Scratch,
    desk: Desk,
    said: RefCell<Vec<ToHub>>,
}

/// An entry with its files, as the hub has it.
#[derive(Clone)]
struct Hub {
    wanted: Wanted,
    files: Vec<File>,
}

impl Machine {
    fn new(name: &str) -> Self {
        let dir = Scratch::new(name);
        for made in ["claude", "acme", "state"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        let desk = Desk::open(dir.join("state/written.json"), Written::default());
        Self {
            dir,
            desk,
            said: RefCell::default(),
        }
    }

    fn roots(&self) -> Roots {
        Roots {
            claude: self.path("claude"),
            workspaces: vec![("acme".into(), self.path("acme"))],
            store: self.path("store"),
        }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.join(path)
    }

    fn put(&self, path: &str, text: &str) {
        let at = self.path(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        let _ = fs::remove_file(&at);
        fs::write(at, text).unwrap();
    }

    fn text(&self, path: &str) -> Option<String> {
        fs::read_to_string(self.path(path)).ok()
    }

    fn work(&mut self, task: Task) {
        let said = &self.said;
        self.desk
            .work(task, &|message| said.borrow_mut().push(message));
    }

    /// A collector that starts again: only the record is left.
    fn restart(&mut self) {
        let record = self.path("state/written.json");
        self.desk = Desk::open(record, Written::default());
    }

    /// Tells the machine what `hub` has and answers what it asks for, as
    /// the hub does; what it says of how the entries stand.
    fn told(&mut self, hub: &[Hub], gone: Vec<Gone>) -> Vec<On> {
        let wanted = hub.iter().map(|one| one.wanted.clone()).collect();
        self.said.borrow_mut().clear();
        self.work(Task::Wanted(self.roots(), wanted, gone));
        self.answered(hub)
    }

    fn checked(&mut self, hub: &[Hub]) -> Vec<On> {
        self.work(Task::Check(self.roots()));
        self.answered(hub)
    }

    fn answered(&mut self, hub: &[Hub]) -> Vec<On> {
        loop {
            let asked: Vec<(i64, u32)> = self
                .said
                .borrow_mut()
                .extract_if(.., |message| matches!(message, ToHub::HarnessNeed { .. }))
                .map(|message| match message {
                    ToHub::HarnessNeed { id, version } => (id, version),
                    _ => unreachable!(),
                })
                .collect();
            if asked.is_empty() {
                break;
            }
            for (id, version) in asked {
                let one = hub.iter().find(|one| one.wanted.id == id).unwrap();
                assert_eq!(one.wanted.version, version);
                let files = one.files.iter().map(FoundFile::of).collect();
                self.work(Task::Files(self.roots(), Body { id, version, files }));
            }
        }
        let said = self.said.borrow();
        let last = said.iter().rev().find_map(|message| match message {
            ToHub::HarnessOn { entries } => Some(entries.clone()),
            _ => None,
        });
        last.unwrap_or_default()
    }

    /// What it proposed since it was last told something.
    fn proposed(&self) -> Vec<Vec<File>> {
        let said = self.said.borrow();
        said.iter()
            .filter_map(|message| match message {
                ToHub::HarnessChanged(body) => {
                    let files = body.files.iter().cloned();
                    Some(files.map(|file| file.file().unwrap()).collect())
                }
                _ => None,
            })
            .collect()
    }
}

fn entry(kind: Kind, scope: Scope, name: &str, version: u32, files: Vec<File>) -> Hub {
    let named = files.iter().map(|file| WantedFile {
        path: file.path.clone(),
        digest: digest(&file.content),
        executable: file.executable,
    });
    Hub {
        wanted: Wanted {
            id: 1,
            kind,
            scope,
            name: name.into(),
            version,
            files: named.collect(),
            refused: Vec::new(),
        },
        files,
    }
}

fn rule(version: u32, text: &str) -> Hub {
    let files = vec![File::text("style.md", text)];
    entry(
        Kind::Instruction,
        Scope::workspace("acme"),
        "style",
        version,
        files,
    )
}

fn skill(version: u32, files: &[(&str, &str)]) -> Hub {
    let files = files.iter().map(|(path, text)| File::text(path, text));
    entry(
        Kind::Skill,
        Scope::Everywhere,
        "tag",
        version,
        files.collect(),
    )
}

fn stands(on: &[On]) -> Vec<(Option<u32>, OnState)> {
    on.iter().map(|one| (one.version, one.state)).collect()
}

const RULE: &str = "acme/.claude/rules/style.md";

#[test]
fn what_is_published_is_written_and_follows_the_next_version() {
    let mut m = Machine::new("harness-writes");
    let mut two = skill(1, &[("SKILL.md", "one"), ("scripts/a.sh", "#!/bin/sh")]);
    two.files[1].executable = true;
    two.wanted.files[1].executable = true;
    two.wanted.id = 2;
    let on = m.told(&[rule(1, "a"), two.clone()], vec![]);
    assert_eq!(stands(&on), [(Some(1), OnState::Written); 2]);
    assert_eq!(m.text(RULE).unwrap(), "a");
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "one");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &str| fs::metadata(m.path(path)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(RULE), 0o444);
        assert_eq!(mode("claude/skills/tag/scripts/a.sh"), 0o555);
    }
    // nothing is left beside, and the sync is told of every file
    let names = fs::read_dir(m.path("acme/.claude/rules")).unwrap().count();
    assert_eq!(names, 1);
    let under = |dir: &str| m.desk.written.under(&m.path(dir));
    let own = |file: &str| {
        [
            format!("{file}.ccdash-style.md.tmp"),
            format!("{file}style.md"),
        ]
    };
    assert_eq!(under("acme"), own(".claude/rules/"));
    assert_eq!(under("acme/.claude"), own("rules/"), "a directory in it");
    assert_eq!(under("").len(), 6, "one above it");
    assert!(under("state").is_empty());

    // a file the next version does not have goes, with its directory
    let mut next = skill(2, &[("SKILL.md", "two")]);
    next.wanted.id = 2;
    let on = m.told(&[rule(2, "b"), next], vec![]);
    assert_eq!(stands(&on), [(Some(2), OnState::Written); 2]);
    assert_eq!(m.text(RULE).unwrap(), "b");
    assert!(!m.path("claude/skills/tag/scripts").exists());
}

#[test]
fn a_name_that_is_there_already_is_never_touched() {
    let mut m = Machine::new("harness-taken");
    m.put(RULE, "mine");
    let on = m.told(&[rule(1, "theirs")], vec![]);
    assert_eq!(stands(&on), [(None, OnState::Taken)]);
    // also with the same text: it is still not ccdash's to change later
    m.put(RULE, "theirs");
    assert_eq!(
        stands(&m.told(&[rule(1, "theirs")], vec![])),
        [(None, OnState::Taken)]
    );
    assert_eq!(
        stands(&m.told(&[rule(2, "new")], vec![])),
        [(None, OnState::Taken)]
    );
    let gone = |hub: &Hub| Gone {
        kind: hub.wanted.kind,
        scope: hub.wanted.scope.clone(),
        name: hub.wanted.name.clone(),
    };
    m.told(&[], vec![gone(&rule(2, "new"))]);
    assert_eq!(m.text(RULE).unwrap(), "theirs");
    // once it is out of the way, it is written
    fs::remove_file(m.path(RULE)).unwrap();
    assert_eq!(
        stands(&m.told(&[rule(2, "new")], vec![])),
        [(Some(2), OnState::Written)]
    );

    // a new version's file whose name somebody took since
    let one = skill(1, &[("SKILL.md", "one")]);
    m.told(std::slice::from_ref(&one), vec![]);
    m.put("claude/skills/tag/notes.md", "mine");
    let two = skill(2, &[("SKILL.md", "two"), ("notes.md", "theirs")]);
    let on = m.told(&[two], vec![]);
    assert_eq!(stands(&on), [(Some(1), OnState::Taken)]);
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "one");
    m.told(&[], vec![gone(&one)]);
    assert_eq!(m.text("claude/skills/tag/notes.md").unwrap(), "mine");
    assert!(m.text("claude/skills/tag/SKILL.md").is_none());
}

#[cfg(unix)]
#[test]
fn nothing_is_written_through_a_link() {
    use std::os::unix::fs::symlink;
    let mut m = Machine::new("harness-links");
    fs::create_dir_all(m.path("elsewhere")).unwrap();
    symlink(m.path("elsewhere"), m.path("acme/.claude")).unwrap();
    assert_eq!(
        stands(&m.told(&[rule(1, "a")], vec![])),
        [(None, OnState::Taken)]
    );
    symlink(m.path("elsewhere"), m.path("claude/skills")).unwrap();
    let one = skill(1, &[("SKILL.md", "one")]);
    assert_eq!(stands(&m.told(&[one], vec![])), [(None, OnState::Taken)]);
    assert_eq!(fs::read_dir(m.path("elsewhere")).unwrap().count(), 0);

    // a link in the place of a written file is somebody's change, and is not read
    let mut m = Machine::new("harness-link-later");
    m.told(&[rule(1, "a")], vec![]);
    m.put("secret", "secret");
    fs::remove_file(m.path(RULE)).unwrap();
    symlink(m.path("secret"), m.path(RULE)).unwrap();
    let on = m.told(&[rule(2, "b")], vec![]);
    assert_eq!(stands(&on), [(Some(1), OnState::Changed)]);
    assert!(m.proposed().is_empty());
    assert_eq!(m.text("secret").unwrap(), "secret");
}

#[test]
fn a_changed_file_is_proposed_once_and_kept_until_it_is_decided() {
    let mut m = Machine::new("harness-changed");
    let mut hub = [skill(1, &[("SKILL.md", "one"), ("b.md", "b")])];
    m.told(&hub, vec![]);
    m.put("claude/skills/tag/SKILL.md", "mine");
    m.put("claude/skills/tag/new.md", "new");
    m.put("claude/skills/tag/.cache/x", "hidden");
    let on = m.checked(&hub);
    assert_eq!(stands(&on), [(Some(1), OnState::Changed)]);
    m.checked(&hub);
    let proposed = m.proposed();
    assert_eq!(proposed.len(), 1, "once");
    let paths: Vec<&str> = proposed[0].iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["SKILL.md", "b.md", "new.md"]);

    // another version does not write over it
    let two = [skill(2, &[("SKILL.md", "two"), ("b.md", "b")])];
    assert_eq!(stands(&m.told(&two, vec![])), [(Some(1), OnState::Changed)]);
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "mine");

    // turned down: the hub's text comes back, what else lies there stays
    hub[0].wanted.refused = vec![tree_of(&proposed[0])];
    assert_eq!(stands(&m.told(&hub, vec![])), [(Some(1), OnState::Written)]);
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "one");
    assert_eq!(m.text("claude/skills/tag/new.md").unwrap(), "new");

    // published: it is what lies there
    m.put("claude/skills/tag/b.md", "better");
    m.checked(&hub);
    let three = [skill(
        3,
        &[("SKILL.md", "one"), ("b.md", "better"), ("new.md", "new")],
    )];
    let mut three = three.to_vec();
    three[0].wanted.files.sort_by(|a, b| a.path.cmp(&b.path));
    let on = m.told(&three, vec![]);
    assert_eq!(stands(&on), [(Some(3), OnState::Written)]);
}

#[test]
fn files_beside_a_skill_are_no_change_of_it() {
    let mut m = Machine::new("harness-beside");
    let hub = [skill(1, &[("SKILL.md", "one")])];
    m.told(&hub, vec![]);
    for n in 0..100 {
        m.put(&format!("claude/skills/tag/cache/{n}.md"), "x");
    }
    m.told(&hub, vec![]);
    assert!(m.proposed().is_empty());
    // a cache too large for a version is left out of a change, not in its way
    m.put("claude/skills/tag/SKILL.md", "mine");
    m.checked(&hub);
    assert_eq!(m.proposed(), [vec![File::text("SKILL.md", "mine")]]);
}

#[test]
fn what_is_deleted_comes_back_and_what_is_removed_goes() {
    let mut m = Machine::new("harness-gone");
    let hub = [rule(1, "a")];
    m.told(&hub, vec![]);
    fs::remove_file(m.path(RULE)).unwrap();
    m.checked(&hub);
    assert_eq!(m.text(RULE).unwrap(), "a");
    // a hub that does not name it any more, without having removed it
    m.told(&[], vec![]);
    assert_eq!(m.text(RULE).unwrap(), "a");
    let gone = || Gone {
        kind: Kind::Instruction,
        scope: Scope::workspace("acme"),
        name: "style".into(),
    };
    m.told(&[], vec![gone()]);
    assert!(m.text(RULE).is_none());
    assert!(m.desk.written.under(&m.path("acme")).is_empty());
    // one that was changed stays, and is ccdash's no more
    m.told(&hub, vec![]);
    m.put(RULE, "mine");
    m.told(&[], vec![gone()]);
    assert_eq!(m.text(RULE).unwrap(), "mine");
    assert_eq!(stands(&m.told(&hub, vec![])), [(None, OnState::Taken)]);
}

#[test]
fn a_collector_that_was_stopped_knows_its_own_files_again() {
    let mut m = Machine::new("harness-stopped");
    m.told(&[skill(1, &[("SKILL.md", "one"), ("b.md", "b1")])], vec![]);
    // stopped after the first file of version 2 was moved, before the second
    let two = skill(2, &[("SKILL.md", "two"), ("b.md", "b2")]);
    let base = m.path("claude");
    let known = m.desk.record.entries[0].files.clone();
    let mut now = m.desk.record.entries[0].clone();
    for file in &two.wanted.files {
        let was = Some(known[&file.path].digest.clone());
        let digest = file.digest.clone();
        now.files.insert(file.path.clone(), Put { digest, was });
    }
    m.desk.hold(now);
    put(
        &base,
        "skills/tag/b.md",
        &two.files[1],
        Some(&known["b.md"]),
    )
    .unwrap();
    m.restart();
    let on = m.told(&[two], vec![]);
    assert_eq!(stands(&on), [(Some(2), OnState::Written)]);
    assert!(m.proposed().is_empty());
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "two");
}

#[test]
fn files_that_are_not_what_was_named_are_not_written() {
    let mut m = Machine::new("harness-digest");
    let mut hub = rule(1, "a");
    hub.files[0].content = b"another".to_vec();
    m.work(Task::Wanted(m.roots(), vec![hub.wanted.clone()], vec![]));
    let files = hub.files.iter().map(FoundFile::of).collect();
    let body = Body {
        id: 1,
        version: 1,
        files,
    };
    let wanted = hub.wanted.clone();
    let roots = m.roots();
    let read = body.read(Kind::Instruction).unwrap();
    let step = m
        .desk
        .settle(&roots, &wanted, Some(&read), &|_| {})
        .unwrap();
    assert!(matches!(step, Step::Stands(OnState::Failed, Some(_))));
    assert!(m.text(RULE).is_none());

    // nor is an entry whose files would leave their place
    let mut out = skill(1, &[("SKILL.md", "one"), ("../../../acme/x", "x")]);
    out.wanted.id = 2;
    let on = m.told(&[out], vec![]);
    assert_eq!(stands(&on), [(None, OnState::Failed)]);
    assert!(!m.path("acme/x").exists());
}

/// A write that fails is said, and tried again with the next look, not
/// at once: the hub is asked for the files one time a look.
#[cfg(unix)]
#[test]
fn what_cannot_be_written_is_said_and_tried_again_with_the_next_look() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut m = Machine::new("harness-failed");
    let shut = |m: &Machine, mode| {
        let at = m.path("acme/.claude/rules");
        fs::create_dir_all(&at).unwrap();
        fs::set_permissions(at, fs::Permissions::from_mode(mode)).unwrap();
    };
    let hub = [rule(1, "a")];
    m.told(&[], vec![]);
    shut(&m, 0o555);
    // NOTE: a `told` that never came to an end would ask for ever
    let on = m.told(&hub, vec![]);
    assert_eq!(stands(&on), [(None, OnState::Failed)]);
    assert!(on[0].why.as_ref().unwrap().contains("denied"), "{on:?}");
    // the next look says nothing new, and once it can it is written
    m.said.borrow_mut().clear();
    assert!(m.checked(&hub).is_empty());
    shut(&m, 0o755);
    assert_eq!(stands(&m.checked(&hub)), [(Some(1), OnState::Written)]);
    assert_eq!(m.text(RULE).unwrap(), "a");
}

#[test]
fn a_workspace_that_is_not_here_is_left_out() {
    let mut m = Machine::new("harness-nowhere");
    let mut hub = rule(1, "a");
    hub.wanted.scope = Scope::workspace("other");
    assert!(m.told(&[hub], vec![]).is_empty());
    fs::remove_dir_all(m.path("acme")).unwrap();
    assert!(m.told(&[rule(1, "a")], vec![]).is_empty());
    assert!(!m.path("acme").exists());
}

/// An edit that comes in after ccdash looked and before it writes stays,
/// and does not count as ccdash's from then on.
#[test]
fn an_edit_that_comes_in_while_it_is_written_stays() {
    let mut m = Machine::new("harness-between");
    m.told(&[rule(1, "a")], vec![]);
    let base = m.path("acme");
    let two = rule(2, "b");
    let known = m.desk.record.entries[0].files.clone();
    m.put(RULE, "mine");
    let place = ".claude/rules/style.md";
    assert!(put(&base, place, &two.files[0], Some(&known["style.md"])).is_err());
    let wrote = m.desk.write(&base, &two.wanted, &two.files, known);
    assert!(wrote.is_err());
    assert_eq!(m.text(RULE).unwrap(), "mine");
    m.restart();
    let on = m.told(&[two], vec![]);
    assert_eq!(stands(&on), [(Some(1), OnState::Changed)]);
    assert_eq!(m.proposed().len(), 1);
    assert_eq!(m.text(RULE).unwrap(), "mine");
}

/// A text that reads as the published one is ccdash's only where ccdash
/// put it there, or where a version holds it as this machine proposed it.
#[test]
fn a_file_that_reads_the_same_is_not_taken_over() {
    let mut m = Machine::new("harness-same");
    m.told(&[skill(1, &[("SKILL.md", "one")])], vec![]);
    m.put("claude/skills/tag/notes.md", "notes");
    let two = skill(2, &[("SKILL.md", "one"), ("notes.md", "notes")]);
    let on = m.told(&[two], vec![]);
    assert_eq!(stands(&on), [(Some(1), OnState::Taken)]);
    m.told(&[skill(3, &[("SKILL.md", "three")])], vec![]);
    assert_eq!(m.text("claude/skills/tag/notes.md").unwrap(), "notes");
    assert_eq!(m.text("claude/skills/tag/SKILL.md").unwrap(), "three");

    // changed here with a file beside it, proposed, and published so
    m.put("claude/skills/tag/SKILL.md", "four");
    m.checked(&[skill(3, &[("SKILL.md", "three")])]);
    assert_eq!(m.proposed().last().unwrap().len(), 2);
    m.restart();
    let four = skill(4, &[("SKILL.md", "four"), ("notes.md", "notes")]);
    let on = m.told(&[four], vec![]);
    assert_eq!(stands(&on), [(Some(4), OnState::Written)]);
    m.told(&[skill(5, &[("SKILL.md", "five")])], vec![]);
    assert!(m.text("claude/skills/tag/notes.md").is_none());
}

#[cfg(unix)]
#[test]
fn a_write_that_failed_leaves_nothing_in_the_record() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut m = Machine::new("harness-unplaced");
    let rules = m.path("acme/.claude/rules");
    fs::create_dir_all(&rules).unwrap();
    fs::set_permissions(&rules, fs::Permissions::from_mode(0o555)).unwrap();
    m.told(&[rule(1, "a")], vec![]);
    fs::set_permissions(&rules, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(m.desk.record.entries.is_empty());
    m.put(RULE, "a");
    let on = m.told(&[rule(2, "b")], vec![]);
    assert_eq!(stands(&on), [(None, OnState::Taken)]);
    assert_eq!(m.text(RULE).unwrap(), "a");
}

/// The bit that lets a file run is set where it is another, with nothing
/// asked for: a file system that keeps none would be written to for ever.
#[cfg(unix)]
#[test]
fn a_mode_alone_is_no_reason_to_write() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut m = Machine::new("harness-mode");
    let hub = [skill(1, &[("SKILL.md", "one")])];
    m.told(&hub, vec![]);
    let at = m.path("claude/skills/tag/SKILL.md");
    fs::set_permissions(&at, fs::Permissions::from_mode(0o755)).unwrap();
    m.said.borrow_mut().clear();
    m.work(Task::Check(m.roots()));
    assert!(m.said.borrow().is_empty(), "{:?}", m.said);
    assert!(!runs(&at));
}

/// Of several directories a workspace may have, the one that is there; and
/// one that was moved takes along what still reads as it was written.
#[test]
fn a_workspace_is_found_where_it_is() {
    let mut m = Machine::new("harness-moved");
    let mut two = rule(1, "b");
    (two.wanted.id, two.wanted.name) = (2, "other".into());
    two.wanted.files[0].path = "other.md".into();
    two.files[0].path = "other.md".into();
    let mut roots = m.roots();
    let gone = ("acme".into(), m.path("gone"));
    roots.workspaces.insert(0, gone);
    let hub = [rule(1, "a"), two];
    let wanted: Vec<Wanted> = hub.iter().map(|one| one.wanted.clone()).collect();
    m.work(Task::Wanted(roots, wanted.clone(), vec![]));
    m.answered(&hub);
    assert_eq!(m.text(RULE).unwrap(), "a");

    fs::rename(m.path("acme"), m.path("moved")).unwrap();
    m.put("moved/.claude/rules/other.md", "mine");
    let mut roots = m.roots();
    roots.workspaces[0].1 = m.path("moved");
    m.said.borrow_mut().clear();
    m.work(Task::Wanted(roots, wanted, vec![]));
    let on = m.answered(&hub);
    let states: Vec<OnState> = on.iter().map(|one| one.state).collect();
    assert_eq!(states, [OnState::Written, OnState::Taken]);
    assert!(m.proposed().is_empty());
}
