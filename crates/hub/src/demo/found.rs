//! What the demo's two machines have on disk of the files Claude Code
//! reads, as their collectors would report it: beside the harness's
//! entries ([`HARNESS`]), so that every way a copy stands to them is met;
//! and how the entries stand on them ([`ON`]).
//! Nothing here is real.

use anyhow::{Context, Result, bail};
use rusqlite::Connection;

use super::script::{HARNESS, HarnessStep, WORKSPACES};
use crate::harness::{self, Encoding, Found, FoundFile, FoundKind, OnState, Place};

const MINUTE: i64 = 60_000;
/// The machines, and how many minutes before now each one's report came.
const MACHINES: &[(&str, i64)] = &[("desk", 2), ("laptop", 9)];
const BOTH: &[&str] = &["desk", "laptop"];

/// A file, a rule or a skill on a machine's disk.
struct OnDisk {
    /// The machines that have it with these files.
    hosts: &'static [&'static str],
    /// The workspace, and the project directory in it; neither: the
    /// Claude directory.
    place: (Option<&'static str>, Option<&'static str>),
    kind: FoundKind,
    path: &'static str,
    /// What its path is a link to.
    link: Option<&'static str>,
    holds: Holds,
}

/// What an item on disk holds.
enum Holds {
    /// These files: (path, text, whether it may run).
    Files(&'static [(&'static str, &'static str, bool)]),
    /// What the version of that number of the harness's entry of that
    /// name holds.
    Version(&'static str, u32),
    /// Nothing that was read: why, and how many files and bytes it has.
    Problem(&'static str, u32, u64),
}

use Holds::{Files, Problem, Version};

const STOREFRONT_ON_DISK: &str = concat!(
    "---\n",
    "paths:\n",
    "  - \"storefront/src/**/*.ts\"\n",
    "---\n",
    "\n",
    "# Storefront tests\n",
    "\n",
    "- A test stands beside its file and runs with `npm test`.\n",
);

const HOME_CLAUDE: &str = concat!(
    "# Everywhere\n",
    "\n",
    "- Answer in short paragraphs; code in fenced blocks with the language named.\n",
    "- Ask before installing a tool: every project has a dev shell.\n",
    "- Dates are ISO 8601, times in UTC unless a place is named.\n",
);

const COMMITS_ON_DISK: &str = concat!(
    "# Commit messages\n",
    "\n",
    "- The subject: `<type>(<scope>): <what changed>`, at most 72 characters,\n",
    "  in the imperative. Types: feat, fix, docs, refactor, test, chore.\n",
    "- A body only when the subject does not say why.\n",
    "- Never commit unless asked to: show the message and wait.\n",
    "- One change a commit: a rename and a fix are two.\n",
);

const ACME_CLAUDE: &str = concat!(
    "# acme\n",
    "\n",
    "The shop (`storefront/`), what bills its orders (`billing/`) and what runs\n",
    "both (`infra/`).\n",
    "\n",
    "- A change to an API of billing is a change to the storefront's client: do\n",
    "  both, or say which is left.\n",
    "- Staging is `staging.acme.example`; nothing here deploys to production.\n",
);

const STOREFRONT_CLAUDE: &str = concat!(
    "# storefront\n",
    "\n",
    "SvelteKit, TypeScript, Vitest.\n",
    "\n",
    "- `npm run dev` serves on port 5173; `npm test -- <path>` runs one file.\n",
    "- Prices come from billing in cents: show them through `formatMoney()`.\n",
    "- Pictures of products are in `static/products/<slug>/`.\n",
);

const PREVIEW_SKILL: &str = concat!(
    "---\n",
    "name: preview-deploy\n",
    "description: Put the current branch on a preview address of the storefront. Use before asking for a review of a change that is seen.\n",
    "---\n",
    "\n",
    "# Preview deploy\n",
    "\n",
    "1. Run `scripts/preview.sh`: it builds the branch and prints the address.\n",
    "2. Open the address and click through what changed.\n",
    "3. Put the address in the first line of the pull request.\n",
);

const PREVIEW_SCRIPT: &str = concat!(
    "#!/usr/bin/env bash\n",
    "set -euo pipefail\n",
    "\n",
    "branch=$(git rev-parse --abbrev-ref HEAD)\n",
    "npm run build\n",
    "../infra/bin/preview push build --name \"${branch//\\//-}\"\n",
);

const PERSONAL_CLAUDE: &str = concat!(
    "# personal\n",
    "\n",
    "- `dotfiles/` is applied with `./install.sh`, never by links made by hand.\n",
    "- `plant-monitor/` runs on the Pi on the shelf: build for it, never on it.\n",
);

const PERSONAL_CLAUDE_LAPTOP: &str = concat!(
    "# personal\n",
    "\n",
    "- `dotfiles/` is applied with `./install.sh`, never by links made by hand.\n",
    "- `plant-monitor/` runs on the Pi on the shelf: build for it, never on it.\n",
    "- Away from home the Pi is reached through the VPN: `ssh plant.vpn`.\n",
);

/// Where the Claude directory's `CLAUDE.md` points: into the Nix store,
/// as Home Manager links it. A collector reads a link that leads there,
/// and none that leads elsewhere out of the Claude directory.
const HOME_LINK: &str =
    "/nix/store/7g2k9x1d3f4c6h8j0l2m4n6p8r0s5v7w-home-manager-files/.claude/CLAUDE.md";

/// What the machines have. In the Claude directory: its `CLAUDE.md`, a
/// link into the Nix store; a rule that differs from the instruction
/// published under its name; a skill with more files than a version
/// takes. In `acme`: the root's `CLAUDE.md`; a rule the same as the
/// published instruction, and one that differs from it; a skill that is the published version on one
/// machine and the draft that machine made on the other; in the
/// storefront a `CLAUDE.md` and a skill with a script, neither in the
/// hub. In `personal`: a `CLAUDE.md` that reads differently on the two.
const FOUND: &[OnDisk] = &[
    OnDisk {
        hosts: BOTH,
        place: (None, None),
        kind: FoundKind::File,
        path: "CLAUDE.md",
        link: Some(HOME_LINK),
        holds: Files(&[("CLAUDE.md", HOME_CLAUDE, false)]),
    },
    OnDisk {
        hosts: BOTH,
        place: (None, None),
        kind: FoundKind::Rule,
        path: "rules/commit-messages.md",
        link: None,
        holds: Files(&[("commit-messages.md", COMMITS_ON_DISK, false)]),
    },
    OnDisk {
        hosts: &["laptop"],
        place: (None, None),
        kind: FoundKind::Skill,
        path: "skills/slide-decks",
        link: None,
        holds: Problem("71 files: a version has at most 64", 71, 1_208_400),
    },
    OnDisk {
        hosts: BOTH,
        place: (Some("acme"), None),
        kind: FoundKind::File,
        path: "CLAUDE.md",
        link: None,
        holds: Files(&[("CLAUDE.md", ACME_CLAUDE, false)]),
    },
    OnDisk {
        hosts: BOTH,
        place: (Some("acme"), None),
        kind: FoundKind::Rule,
        path: ".claude/rules/money-in-cents.md",
        link: None,
        holds: Version("money-in-cents", 1),
    },
    OnDisk {
        hosts: BOTH,
        place: (Some("acme"), None),
        kind: FoundKind::Rule,
        path: ".claude/rules/storefront-tests.md",
        link: None,
        holds: Files(&[("storefront-tests.md", STOREFRONT_ON_DISK, false)]),
    },
    OnDisk {
        hosts: &["desk"],
        place: (Some("acme"), None),
        kind: FoundKind::Skill,
        path: ".claude/skills/incident-notes",
        link: None,
        holds: Version("incident-notes", 1),
    },
    // NOTE: the draft the demo has as made on this machine
    OnDisk {
        hosts: &["laptop"],
        place: (Some("acme"), None),
        kind: FoundKind::Skill,
        path: ".claude/skills/incident-notes",
        link: None,
        holds: Version("incident-notes", 3),
    },
    OnDisk {
        hosts: BOTH,
        place: (Some("acme"), Some("storefront")),
        kind: FoundKind::File,
        path: "CLAUDE.md",
        link: None,
        holds: Files(&[("CLAUDE.md", STOREFRONT_CLAUDE, false)]),
    },
    OnDisk {
        hosts: &["desk"],
        place: (Some("acme"), Some("storefront")),
        kind: FoundKind::Skill,
        path: ".claude/skills/preview-deploy",
        link: None,
        holds: Files(&[
            ("SKILL.md", PREVIEW_SKILL, false),
            ("scripts/preview.sh", PREVIEW_SCRIPT, true),
        ]),
    },
    OnDisk {
        hosts: &["desk"],
        place: (Some("personal"), None),
        kind: FoundKind::File,
        path: "CLAUDE.md",
        link: None,
        holds: Files(&[("CLAUDE.md", PERSONAL_CLAUDE, false)]),
    },
    OnDisk {
        hosts: &["laptop"],
        place: (Some("personal"), None),
        kind: FoundKind::File,
        path: "CLAUDE.md",
        link: None,
        holds: Files(&[("CLAUDE.md", PERSONAL_CLAUDE_LAPTOP, false)]),
    },
];

/// How an entry stands on a machine: its name, the machine, the version
/// that lies there, the state, and why.
type Stands = (
    &'static str,
    &'static str,
    Option<u32>,
    OnState,
    Option<&'static str>,
);

/// How the entries stand on the machines, as each last said. It goes with
/// what [`FOUND`] says is on their disks.
const ON: &[Stands] = &[
    ("commit-messages", "desk", None, OnState::Taken, Some(TAKEN)),
    (
        "commit-messages",
        "laptop",
        None,
        OnState::Taken,
        Some(TAKEN),
    ),
    (
        "storefront-tests",
        "desk",
        None,
        OnState::Taken,
        Some(TAKEN_TESTS),
    ),
    (
        "storefront-tests",
        "laptop",
        None,
        OnState::Taken,
        Some(TAKEN_TESTS),
    ),
    ("incident-notes", "desk", Some(1), OnState::Written, None),
    (
        "incident-notes",
        "laptop",
        Some(1),
        OnState::Changed,
        Some(
            "`SKILL.md` was changed here: left as it is until the change is published or rejected",
        ),
    ),
    ("money-in-cents", "desk", Some(1), OnState::Written, None),
    ("money-in-cents", "laptop", Some(1), OnState::Written, None),
    (
        "product-pages",
        "laptop",
        None,
        OnState::Failed,
        Some("No space left on device (os error 28)"),
    ),
];
const TAKEN_TESTS: &str =
    "`.claude/rules/storefront-tests.md` is there already, and ccdash did not write it";
const TAKEN: &str = "`rules/commit-messages.md` is there already, and ccdash did not write it";

/// The files of version `number` of the harness's entry `name`, as a
/// machine that has them on disk reports them.
fn version(name: &str, number: u32) -> Result<Vec<FoundFile>> {
    let drafts = HARNESS
        .iter()
        .filter(|entry| entry.name == name)
        .flat_map(|entry| entry.steps)
        .filter_map(|(_, step)| match step {
            HarnessStep::Draft { files, .. } => Some(*files),
            _ => None,
        });
    let files = { drafts }
        .nth(number as usize - 1)
        .with_context(|| format!("the demo has no version {number} of {name}"))?;
    files
        .iter()
        .map(|(path, content, executable)| {
            let text = std::str::from_utf8(content)
                .with_context(|| format!("the demo's {name}: {path} is no text"))?;
            Ok(file(path, text, *executable))
        })
        .collect()
}

fn file(path: &str, text: &str, executable: bool) -> FoundFile {
    FoundFile {
        path: path.to_owned(),
        content: text.to_owned(),
        encoding: Encoding::Text,
        executable,
    }
}

/// `item` as a collector's report has it.
fn found(item: &OnDisk) -> Result<Found> {
    let place = match item.place {
        (Some(workspace), Some(project)) => Place::project(workspace, project),
        (Some(workspace), None) => Place::workspace(workspace),
        (None, _) => Place::everywhere(),
    };
    let mut found = Found {
        place,
        kind: item.kind,
        path: item.path.to_owned(),
        link: item.link.map(str::to_owned),
        problem: None,
        count: 0,
        bytes: 0,
        files: Vec::new(),
    };
    match item.holds {
        Files(files) => {
            let files = files.iter();
            found.files = files
                .map(|(path, text, runs)| file(path, text, *runs))
                .collect();
        }
        Version(name, number) => found.files = version(name, number)?,
        Problem(why, count, bytes) => {
            found.problem = Some(why.to_owned());
            (found.count, found.bytes) = (count, bytes);
        }
    }
    Ok(found)
}

/// Keeps [`FOUND`] as the report of each machine that has it, taken a few
/// minutes before `now`, through the store's own function.
///
/// # Errors
///
/// The database's own; an item the store refuses, which is a mistake in
/// [`FOUND`].
pub(super) fn keep(conn: &Connection, now: i64) -> Result<()> {
    let workspaces: Vec<String> = WORKSPACES.iter().map(|ws| (*ws).to_owned()).collect();
    for (host, ago) in MACHINES {
        let has = FOUND.iter().filter(|item| item.hosts.contains(host));
        let report: Vec<Found> = has.map(found).collect::<Result<_>>()?;
        let at = now - ago * MINUTE;
        let kept = harness::found::replace(conn, host, report, &workspaces, at)?;
        if kept.refused > 0 {
            bail!(
                "the demo's files on {host}: {} of them refused",
                kept.refused
            );
        }
        let mut on = Vec::new();
        for (name, _, version, state, why) in ON.iter().filter(|one| one.1 == *host) {
            let id = HARNESS.iter().position(|demo| demo.name == *name);
            on.push(harness::On {
                id: id.context("an entry of the demo")? as i64 + 1,
                version: *version,
                state: *state,
                why: why.map(str::to_owned),
            });
        }
        harness::machines::stands(conn, host, &on, at)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        demo::seed::keep_harness,
        harness::found::{FoundItem, FoundScope, Standing},
        store::Store,
        util::now_ms,
        visibility::Sight,
    };

    #[tokio::test]
    async fn what_the_machines_have_on_disk_stands_to_the_entries_in_every_way() {
        let dir = crate::fsx::Scratch::new("ccdash-demo-found");
        let store = Store::open(&dir.join("ccdash.db"), Default::default()).unwrap();
        let now = now_ms();
        let (found, entries, skill) = store
            .exec(move |conn| -> Result<_> {
                let all = Sight::everything();
                keep_harness(conn, now)?;
                let found = harness::found::list(conn, &all)?;
                let script = found
                    .iter()
                    .find(|item| item.name.as_deref() == Some("preview-deploy"));
                let skill = harness::found::view(conn, script.unwrap().copies[0].id, &all)?;
                Ok((found, harness::list(conn, true, &all)?, skill))
            })
            .await
            .unwrap()
            .unwrap();
        // the entries are what they were: nothing found made or changed a version
        assert_eq!(entries.len(), HARNESS.len());
        let mut ids: Vec<i64> = entries.iter().map(|entry| entry.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, (1..=HARNESS.len() as i64).collect::<Vec<_>>());
        let versions = entries
            .iter()
            .flat_map(|e| e.published.iter().chain(&e.drafts));
        assert!(versions.into_iter().all(|version| version.found.is_none()));

        let at = |workspace: Option<&str>, project: Option<&str>, path: &str| -> &FoundItem {
            let here = |item: &&FoundItem| {
                (
                    item.workspace.as_deref(),
                    item.project.as_deref(),
                    item.path.as_str(),
                ) == (workspace, project, path)
            };
            found
                .iter()
                .find(here)
                .unwrap_or_else(|| panic!("no {path}"))
        };
        assert_eq!(found.len(), 10, "{found:#?}");
        let entry = |name: &str| entries.iter().find(|e| e.name == name).unwrap().id;
        let stands = |item: &FoundItem| -> Vec<(Vec<String>, Standing)> {
            let copies = item.copies.iter();
            copies
                .map(|copy| (copy.machines.clone(), copy.standing.clone()))
                .collect()
        };
        let both = || vec!["desk".to_owned(), "laptop".to_owned()];
        let on = |host: &str| vec![host.to_owned()];

        // the Claude directory: a link, a rule that differs, a skill that was not read
        let home = at(None, None, "CLAUDE.md");
        assert_eq!((home.scope, &home.name), (FoundScope::Everywhere, &None));
        assert_eq!(stands(home), [(both(), Standing::Absent)]);
        assert_eq!(home.copies[0].link.as_deref(), Some(HOME_LINK));
        assert!(
            HOME_LINK.starts_with("/nix/store/"),
            "a link a collector reads"
        );
        assert_eq!(home.copies[0].seen_at, now - 2 * MINUTE, "the newest look");
        let commits = at(None, None, "rules/commit-messages.md");
        let differs = Standing::Differs {
            entry: entry("commit-messages"),
            name: "commit-messages".into(),
            version: 4,
        };
        assert_eq!(stands(commits), [(both(), differs)]);
        let decks = at(None, None, "skills/slide-decks");
        assert_eq!(stands(decks), [(on("laptop"), Standing::Absent)]);
        let unread = &decks.copies[0];
        assert_eq!(
            unread.problem.as_deref(),
            Some("71 files: a version has at most 64")
        );
        assert_eq!(
            (unread.files, unread.bytes, unread.lines),
            (71, 1_208_400, None)
        );
        assert_eq!(unread.applies, harness::Applies::Unread);

        // acme: the root's file, a rule as published, a skill published here and a draft there
        assert_eq!(
            stands(at(Some("acme"), None, "CLAUDE.md")),
            [(both(), Standing::Absent)]
        );
        let money = at(Some("acme"), None, ".claude/rules/money-in-cents.md");
        let same = |name: &str, version| Standing::Same {
            entry: entry(name),
            name: name.into(),
            version,
        };
        assert_eq!(stands(money), [(both(), same("money-in-cents", 1))]);
        assert!(matches!(
            money.copies[0].applies,
            harness::Applies::Paths { .. }
        ));
        let incident = at(Some("acme"), None, ".claude/skills/incident-notes");
        let waiting = Standing::Waiting {
            entry: entry("incident-notes"),
            name: "incident-notes".into(),
            version: 3,
        };
        assert_eq!(
            stands(incident),
            [
                (on("desk"), same("incident-notes", 1)),
                (on("laptop"), waiting)
            ]
        );

        // a project of it: neither is in the hub
        let storefront = at(Some("acme"), Some("storefront"), "CLAUDE.md");
        assert_eq!(stands(storefront), [(both(), Standing::Absent)]);
        let preview = at(
            Some("acme"),
            Some("storefront"),
            ".claude/skills/preview-deploy",
        );
        assert_eq!(stands(preview), [(on("desk"), Standing::Absent)]);
        let skill = skill.unwrap();
        let runs: Vec<(&str, bool)> = skill
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.executable))
            .collect();
        assert_eq!(runs, [("SKILL.md", false), ("scripts/preview.sh", true)]);

        // personal: one file, two texts
        let personal = at(Some("personal"), None, "CLAUDE.md");
        assert_eq!(
            stands(personal),
            [
                (on("desk"), Standing::Absent),
                (on("laptop"), Standing::Absent)
            ]
        );
        assert_ne!(personal.copies[0].bytes, personal.copies[1].bytes);
    }
}
