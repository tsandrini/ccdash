//! The demo's fictional world: a work workspace (`acme`) and a personal one
//! on two machines, a week of sessions, the live ones, the notes, and the
//! instructions and skills of the harness.
//! Nothing here is real; `{dir}` in a tool input is the project directory.

/// Where the fictional workspaces live on both machines.
pub const ROOT: &str = "/home/demo/code";
/// The home of the made-up machines' user.
pub const HOME: &str = "/home/demo";
pub const WORKSPACES: &[&str] = &["acme", "personal"];
/// Project directories under each workspace, as the collectors report them.
pub const PROJECTS: &[(&str, &[&str])] = &[
    ("acme", &["storefront", "billing", "infra"]),
    ("personal", &["dotfiles", "plant-monitor"]),
];

/// Directories under each workspace that are no projects in ccdash: what
/// New project offers to add as they are.
pub const DIRECTORIES: &[(&str, &[&str])] = &[
    ("acme", &["design-system", "playground"]),
    ("personal", &["recipes"]),
];
/// What the second machine has beside [`DIRECTORIES`], and the owner of the
/// repository each is of: one of another name's, one of a name the first
/// machine does not have.
pub const SECOND_HAS: &[(&str, &str, &str)] = &[
    ("acme", "playground", "someone-else"),
    ("acme", "prototype", "someone-else"),
];
/// The workspace the owner archived (its name, days ago), with its
/// projects and the titles of its notes.
pub const ARCHIVED: (&str, i64) = ("freelance", 40);
pub const ARCHIVED_PROJECTS: &[&str] = &["client-site", "invoices"];
pub const ARCHIVED_NOTES: &[&str] = &[
    "The client's site is deployed by hand on Fridays",
    "Invoices are numbered per year, not per client",
];
/// Directories below [`HOME`] that belong to no workspace, and whether each
/// is a git repository: what New workspace can take as it is.
pub const LOOSE: &[(&str, bool)] = &[
    ("Documents", false),
    ("Downloads", false),
    ("code/open-source", false),
    ("code/open-source/htmx-notes", true),
    ("code/open-source/rust-by-night", true),
    ("code/open-source/talks", false),
    ("code/scratch", false),
];
/// A machine no session ran on: it has a directory where [`WORKSPACES`]'
/// first one would be, with these in it (and whether each is a git
/// repository), and nobody said yet whether it is the workspace.
pub const WORKSHOP: &str = "workshop";
pub const WORKSHOP_HAS: &[(&str, bool)] =
    &[("taxes-2025", true), ("infra", true), ("scans", false)];
/// A machine that is off, and for how many days.
pub const AWAY: (&str, i64) = ("old-laptop", 23);
/// The files in every directory of [`PROJECTS`] and [`DIRECTORIES`], for a
/// path typed in a prompt: names only, there is nothing in them.
pub const TREE: &[&str] = &[
    ".envrc",
    ".github/workflows/ci.yml",
    ".gitignore",
    "README.md",
    "docs/architecture.md",
    "docs/on call.md",
    "docs/release.md",
    "flake.nix",
    "package.json",
    "src/api/client.ts",
    "src/api/errors.ts",
    "src/api/retry.ts",
    "src/app.ts",
    "src/checkout/cart.ts",
    "src/checkout/coupon.ts",
    "tests/cart.test.ts",
    "tests/client.test.ts",
];
/// A project the owner removed (workspace, name, days ago), its directory
/// still on the machines, with the titles of the notes archived with it.
pub const REMOVED: (&str, &str, i64) = ("acme", "old-checkout", 12);
pub const REMOVED_NOTES: &[&str] = &[
    "The old checkout posts the cart twice on a slow network",
    "Old checkout: the coupon field is validated on the client only",
];
/// What open sessions ask the owner for (the session's id, the name,
/// why): a directory that is no project yet, and a project that nothing
/// has yet, which the session's machine is to make.
pub const REQUESTS: &[(&str, &str, &str)] = &[
    (
        "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e",
        "design-system",
        "The badge takes its colours from design-system's tokens; what I learn about them belongs \
            under that project.",
    ),
    (
        "0d7f3b1c-5e9a-4c2d-e6fa-8b4a1d7c5f9b",
        "nixos-upgrade",
        "The move to 26.05 touches every host, not staging alone: a project of its own for its \
            checklist and what breaks on the way.",
    ),
];

pub struct Session {
    pub id: &'static str,
    pub host: &'static str,
    /// `<workspace>/<project>` under [`ROOT`].
    pub dir: &'static str,
    pub title: &'static str,
    /// Model id and display name.
    pub model: (&'static str, &'static str),
    /// Minutes before now it started.
    pub ago_min: i64,
    pub turns: &'static [Turn],
}

pub struct Turn {
    /// Minutes the owner took before this prompt (after the previous reply).
    pub idle_min: i64,
    pub prompt: &'static str,
    pub steps: &'static [Step],
    /// Claude's reply at the end of the turn; empty while it still works.
    pub reply: &'static str,
}

pub enum Step {
    /// A tool call: name, input (JSON), seconds it ran.
    Tool(&'static str, &'static str, u32),
    /// A shell command, its output, seconds it ran.
    Bash(&'static str, &'static str, u32),
    /// A shell command that asked first: answered after `wait` seconds.
    Asked {
        command: &'static str,
        output: &'static str,
        wait: u32,
        secs: u32,
    },
    /// Text Claude showed between tool calls.
    Say(&'static str),
    /// A picture Claude looked at: a name of [`FILES`].
    Look(&'static str),
    /// A file Claude showed (a name of [`FILES`]), and what it said of it.
    Show(&'static str, &'static str),
    /// A subagent starts: its type, its name, what it is told, and the one
    /// that started it when that is a subagent too.
    Agent(
        &'static str,
        &'static str,
        &'static str,
        Option<&'static str>,
    ),
    /// The session writes to the subagent of a name again.
    Tell(&'static str, &'static str),
    /// What the subagent of a name does: the tool, its input (JSON), its
    /// output, seconds it ran.
    Does(&'static str, &'static str, &'static str, &'static str, u32),
    /// The subagent of a name is done and says this.
    Back(&'static str, &'static str),
}

use Step::{Agent, Asked, Back, Bash, Does, Look, Say, Show, Tell, Tool};

use crate::{
    actors::HUBS_TOKEN,
    attachments::Source,
    harness::{Kind, OriginKind},
};

const MODEL_OPUS: (&str, &str) = ("claude-opus-5-5", "Opus 5.5");
const MODEL_SONNET: (&str, &str) = ("claude-sonnet-5-5", "Sonnet 5.5");
const MODEL_FABLE: (&str, &str) = ("claude-fable-5-1", "Fable 5.1");

/// A model of a stand-in's Claude Code: what `--model` takes, the full name
/// behind it, Claude Code's name for it, what it is for, and whether it
/// takes an effort level.
pub type Model = (&'static str, &'static str, &'static str, &'static str, bool);

/// What each machine's Claude Code can run a session on; the laptop's is an
/// older one.
pub const MODELS: &[(&str, &[Model])] = &[
    (
        "desk",
        &[
            ("opus", "claude-opus-5-6", "Opus 5.6", COMPLEX, true),
            (
                "claude-opus-5-5",
                "claude-opus-5-5",
                "Opus 5.5",
                COMPLEX,
                true,
            ),
            ("fable", "claude-fable-5-2", "Fable 5.2", TOUGHEST, true),
            ("sonnet", "claude-sonnet-5-6", "Sonnet 5.6", SIMPLER, true),
            (
                "claude-sonnet-5-5",
                "claude-sonnet-5-5",
                "Sonnet 5.5",
                SIMPLER,
                true,
            ),
            ("haiku", "claude-haiku-5-5", "Haiku 5.5", QUICK, true),
            (
                "claude-fable-5-1",
                "claude-fable-5-1",
                "Fable 5.1",
                TOUGHEST,
                true,
            ),
            (
                "claude-haiku-4-5",
                "claude-haiku-4-5",
                "Haiku 4.5",
                QUICK,
                false,
            ),
        ],
    ),
    (
        "laptop",
        &[
            ("opus", "claude-opus-5-5", "Opus 5.5", COMPLEX, true),
            ("fable", "claude-fable-5-1", "Fable 5.1", TOUGHEST, true),
            ("sonnet", "claude-sonnet-5-5", "Sonnet 5.5", SIMPLER, true),
            ("haiku", "claude-haiku-4-5", "Haiku 4.5", QUICK, false),
        ],
    ),
];
const COMPLEX: &str = "For complex work and everyday tasks";
const TOUGHEST: &str = "For your toughest challenges";
const SIMPLER: &str = "Most efficient for simpler tasks";
const QUICK: &str = "Fastest for quick answers";

const TESTS_CHECKOUT: &str = " ✓ src/lib/checkout/summary.test.ts (6 tests) 412ms\n\n Test Files  1 passed (1)\n      Tests  6 passed (6)\n   Duration  1.94s";
const CARGO_INVOICE: &str = "running 23 tests\ntest invoice::totals::rounds_each_line ... ok\ntest invoice::totals::sums_in_cents ... ok\n…\ntest result: ok. 23 passed; 0 failed; 0 ignored";

/// A week of finished sessions, oldest first.
pub const HISTORY: &[Session] = &[
    Session {
        id: "5f1c2a90-3b7e-4c1d-9a51-0d2e8f6b7c11",
        host: "desk",
        dir: "acme/storefront",
        title: "Checkout: tax in the order summary",
        model: MODEL_OPUS,
        ago_min: 9_790,
        turns: &[
            Turn {
                idle_min: 0,
                prompt: "The checkout only shows tax on the receipt. Show it in the order summary before the payment step, for the shipping country.",
                steps: &[
                    Tool("Grep", r#"{"pattern":"taxFor","path":"{dir}/src"}"#, 2),
                    Tool(
                        "Read",
                        r#"{"file_path":"{dir}/src/lib/checkout/Summary.svelte"}"#,
                        1,
                    ),
                    Tool("Read", r#"{"file_path":"{dir}/src/lib/tax.ts"}"#, 1),
                    Say(
                        "`tax.ts` already computes the rate per country; the summary never asks for it.",
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/lib/checkout/Summary.svelte","old_string":"<Row label=\"Subtotal\"","new_string":"<Row label=\"Tax\" value={taxFor(country, subtotal)} />\n<Row label=\"Subtotal\""}"#,
                        2,
                    ),
                    Asked {
                        command: "npm run test -- checkout",
                        output: TESTS_CHECKOUT,
                        wait: 35,
                        secs: 22,
                    },
                ],
                reply: "The order summary now shows tax before the payment step:\n\n- `Summary.svelte` calls `taxFor(country, subtotal)` and renders it under the subtotal.\n- It follows the shipping country when that changes.\n\nThe checkout tests pass (6 of 6).",
            },
            Turn {
                idle_min: 6,
                prompt: "Round it the way the receipt does.",
                steps: &[
                    Tool(
                        "Read",
                        r#"{"file_path":"{dir}/src/lib/receipt/format.ts"}"#,
                        1,
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/lib/checkout/Summary.svelte","old_string":"taxFor(country, subtotal)","new_string":"formatMoney(taxFor(country, subtotal))"}"#,
                        2,
                    ),
                    Bash("npm run test -- checkout", TESTS_CHECKOUT, 21),
                ],
                reply: "Both now go through `formatMoney()`, so the summary and the receipt round the same way (half to even, to the cent). Tests pass.",
            },
        ],
    },
    Session {
        id: "8a3d6e21-94c0-4f8b-b2e7-1c5a9d0f3e42",
        host: "laptop",
        dir: "personal/plant-monitor",
        title: "Moisture graph for the last 30 days",
        model: MODEL_SONNET,
        ago_min: 8_960,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Add a page with the soil moisture of each plant over the last 30 days, one line per plant.",
            steps: &[
                Tool("Glob", r#"{"pattern":"{dir}/web/src/**/*.svelte"}"#, 1),
                Tool("Read", r#"{"file_path":"{dir}/server/readings.py"}"#, 1),
                Tool(
                    "Write",
                    r#"{"file_path":"{dir}/web/src/routes/moisture/+page.svelte","content":"<script>…</script>"}"#,
                    3,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/server/readings.py","old_string":"def latest(","new_string":"def series(plant, days=30):\n    …\n\ndef latest("}"#,
                    2,
                ),
                Bash("pytest -q server", "........\n8 passed in 0.41s", 6),
            ],
            reply: "There is a **Moisture** page now: one line per plant over 30 days, from a new `series()` query that averages the 10-minute readings per hour. The server tests pass.",
        }],
    },
    Session {
        id: "c2e7f4b8-1d6a-4e3f-8c90-5b2a7d1e9f03",
        host: "desk",
        dir: "acme/billing",
        title: "Invoice totals off by a cent",
        model: MODEL_OPUS,
        ago_min: 8_400,
        turns: &[Turn {
            idle_min: 0,
            prompt: "A customer's invoice total is one cent higher than the sum of its lines. Find out why and fix it.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/src/invoice/totals.rs"}"#, 1),
                Tool("Grep", r#"{"pattern":"as f64","path":"{dir}/src"}"#, 1),
                Say(
                    "The total is summed as `f64` and rounded once at the end, while each line is rounded on its own.",
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/invoice/totals.rs","old_string":"lines.iter().map(|l| l.amount as f64).sum::<f64>()","new_string":"lines.iter().map(|l| l.cents).sum::<i64>()"}"#,
                    2,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/invoice/totals.rs","old_string":"fn total(","new_string":"/// In cents, as the lines are.\nfn total("}"#,
                    1,
                ),
                Bash("cargo test invoice", CARGO_INVOICE, 48),
            ],
            reply: "The total summed floating-point amounts and rounded once, while every line was rounded to the cent on its own, so three lines of x.xx5 drifted by a cent. It now sums the lines' integer cents. I added a test with that invoice's lines; all 23 pass.",
        }],
    },
    Session {
        id: "0b9e3c7a-5f21-4d8e-a6b4-2e8c1f7d5a64",
        host: "desk",
        dir: "acme/infra",
        title: "Rotate the staging TLS certificate",
        model: MODEL_OPUS,
        ago_min: 7_080,
        turns: &[Turn {
            idle_min: 0,
            prompt: "The staging certificate expires on Friday. Move staging to ACME (Let's Encrypt) like production.",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/hosts/staging/default.nix"}"#,
                    1,
                ),
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/hosts/production/tls.nix"}"#,
                    1,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/hosts/staging/default.nix","old_string":"sslCertificate = ./certs/staging.pem;","new_string":"enableACME = true;"}"#,
                    2,
                ),
                Asked {
                    command: "nix build .#nixosConfigurations.staging.config.system.build.toplevel",
                    output: "/nix/store/4qz…-nixos-system-staging-26.05",
                    wait: 70,
                    secs: 95,
                },
            ],
            reply: "Staging now gets its certificate from Let's Encrypt as production does; the old PEM is out of the configuration and the system builds. Deploying needs the VPN, so I left that to you: `deploy .#staging`.",
        }],
    },
    Session {
        id: "d4f8a2c6-7e3b-4a9d-8f15-6c0e2b9a4d75",
        host: "laptop",
        dir: "personal/dotfiles",
        title: "Neovim: format on save for Rust only",
        model: MODEL_SONNET,
        ago_min: 6_610,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Format on save keeps reformatting markdown. Keep it for Rust, drop it everywhere else.",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/nvim/lua/plugins/format.lua"}"#,
                    1,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/nvim/lua/plugins/format.lua","old_string":"format_on_save = { timeout_ms = 500 }","new_string":"format_on_save = function(buf)\n  if vim.bo[buf].filetype == \"rust\" then return { timeout_ms = 500 } end\nend"}"#,
                    2,
                ),
            ],
            reply: "Format on save now runs for Rust buffers only; everything else formats on `<leader>f` as before.",
        }],
    },
    Session {
        id: "e6a1b5d9-2c4f-4e7a-9b38-7d3f0c1a8e86",
        host: "desk",
        dir: "acme/storefront",
        title: "Flaky cart e2e test",
        model: MODEL_OPUS,
        ago_min: 5_790,
        turns: &[Turn {
            idle_min: 0,
            prompt: "cart.spec.ts fails about one run in ten on CI. Make it reliable.",
            steps: &[
                Bash(
                    "npx playwright test cart.spec.ts --repeat-each 10",
                    "  1 failed\n    [chromium] › cart.spec.ts:41:3 › removes an item\n  9 passed (48.2s)",
                    52,
                ),
                Tool("Read", r#"{"file_path":"{dir}/tests/cart.spec.ts"}"#, 1),
                Say(
                    "The test clicks Remove before the cart's fetch settles; the click lands on a row that is about to re-render.",
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/tests/cart.spec.ts","old_string":"await page.click('text=Remove')","new_string":"await expect(page.getByRole('row')).toHaveCount(2)\nawait page.getByRole('button', { name: 'Remove' }).first().click()"}"#,
                    2,
                ),
                Bash(
                    "npx playwright test cart.spec.ts --repeat-each 20",
                    "  20 passed (1.6m)",
                    98,
                ),
            ],
            reply: "The test now waits for the cart's rows before clicking Remove, and clicks the button by its role instead of the text. 20 runs in a row pass.",
        }],
    },
    Session {
        id: "f7b2c8e3-9d5a-4b1c-8e62-3a9f1d7c0b97",
        host: "desk",
        dir: "acme/billing",
        title: "Late-fee reminders: design",
        model: MODEL_FABLE,
        ago_min: 4_590,
        turns: &[
            Turn {
                idle_min: 0,
                prompt: "We need reminder emails for overdue invoices, with a late fee after the second one. Propose a design before writing code.",
                steps: &[
                    Tool("Read", r#"{"file_path":"{dir}/src/invoice/mod.rs"}"#, 1),
                    Tool("Read", r#"{"file_path":"{dir}/src/mail/templates.rs"}"#, 1),
                    Tool("Grep", r#"{"pattern":"due_at","path":"{dir}/src"}"#, 1),
                ],
                reply: "A proposal:\n\n1. A daily job picks invoices 7 and 14 days past `due_at` that have no reminder of that step yet.\n2. Reminder 1 is a nudge; reminder 2 adds the late fee as a new invoice line (2 %, at least 5 EUR).\n3. A `reminders` table records what was sent, so a rerun never sends twice.\n\nShall I write it up as a document for the team?",
            },
            Turn {
                idle_min: 9,
                prompt: "Yes, write it up. The fee is 2 %, at least 5 EUR, at most 50.",
                steps: &[Tool(
                    "mcp__plugin_ccdash_ccdash__doc_write",
                    r#"{"slug":"billing--late-fee-reminders","title":"Late-fee reminders: design"}"#,
                    2,
                )],
                reply: "Written as the document **Late-fee reminders: design**, with the cap at 50 EUR and the rerun guarantee spelled out.",
            },
        ],
    },
    Session {
        id: "1a8c4e2f-6b9d-4f3a-b7c1-9e5d2a8f6c08",
        host: "laptop",
        dir: "acme/storefront",
        title: "Product images: lazy loading",
        model: MODEL_SONNET,
        ago_min: 4_210,
        turns: &[Turn {
            idle_min: 0,
            prompt: "The category page loads every product image at once. Lazy-load the ones below the fold.",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/src/lib/catalog/ProductCard.svelte"}"#,
                    1,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/lib/catalog/ProductCard.svelte","old_string":"<img src={image}","new_string":"<img loading={eager ? 'eager' : 'lazy'} decoding=\"async\" src={image}"}"#,
                    2,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/routes/category/[slug]/+page.svelte","old_string":"<ProductCard {product}","new_string":"<ProductCard {product} eager={i < 8}"}"#,
                    2,
                ),
                Bash("npm run build", "✓ built in 7.81s", 14),
            ],
            reply: "The first eight cards (one screen) load at once; the rest load as they scroll in. The page's transfer on a cold load drops from 6.1 MB to 1.4 MB.",
        }],
    },
    Session {
        id: "2b9d5f3a-7c1e-4a4b-c8d2-0f6e3b9a7d19",
        host: "desk",
        dir: "acme/infra",
        title: "Postgres backups to the new bucket",
        model: MODEL_OPUS,
        ago_min: 3_020,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Point the nightly Postgres backups at the new bucket and check one restores.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/modules/backup.nix"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/modules/backup.nix","old_string":"repository = \"s3:backups-old/pg\";","new_string":"repository = \"s3:acme-backups-2026/pg\";"}"#,
                    2,
                ),
                Asked {
                    command: "restic -r s3:acme-backups-2026/pg snapshots --latest 1",
                    output: "ID        Time                 Host        Tags\n3f9a1c2e  2026-11-05 03:30:12  db-1        nightly\n1 snapshots",
                    wait: 25,
                    secs: 6,
                },
                Asked {
                    command: "restic -r s3:acme-backups-2026/pg restore latest --target /tmp/restore-check --include /pg/dump.sql",
                    output: "restoring <Snapshot 3f9a1c2e> to /tmp/restore-check\nSummary: Restored 1 files (412.338 MiB) in 0:21",
                    wait: 15,
                    secs: 24,
                },
            ],
            reply: "Backups go to `acme-backups-2026` from tonight. Last night's snapshot is already there and restores (412 MiB dump, 21 s); I removed the check's copy afterwards.",
        }],
    },
    Session {
        id: "3c0e6a4b-8d2f-4b5c-d9e3-1a7f4c0b8e2a",
        host: "laptop",
        dir: "personal/plant-monitor",
        title: "Battery warning for the sensor",
        model: MODEL_SONNET,
        ago_min: 2_480,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Warn me when a sensor's battery drops under 20 %.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/server/alerts.py"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/server/alerts.py","old_string":"ALERTS = [","new_string":"ALERTS = [\n    Alert(\"battery\", lambda r: r.battery_pct < 20, \"{plant}: battery at {battery_pct} %\"),"}"#,
                    2,
                ),
                Bash("pytest -q server", ".........\n9 passed in 0.44s", 6),
            ],
            reply: "A sensor under 20 % now sends one notification a day until it is charged.",
        }],
    },
    Session {
        id: "4d1f7b5c-9e3a-4c6d-e0f4-2b8a5d1c9f3b",
        host: "desk",
        dir: "acme/billing",
        title: "Late-fee reminders: implement",
        model: MODEL_OPUS,
        ago_min: 1_510,
        turns: &[
            Turn {
                idle_min: 0,
                prompt: "Implement the late-fee reminders from the design document, step 1 and 3 first.",
                steps: &[
                    Tool(
                        "mcp__plugin_ccdash_ccdash__recall",
                        r#"{"slug":"billing--late-fee-reminders"}"#,
                        1,
                    ),
                    Tool(
                        "Write",
                        r#"{"file_path":"{dir}/migrations/0042_reminders.sql","content":"CREATE TABLE reminders (…);"}"#,
                        2,
                    ),
                    Tool(
                        "Write",
                        r#"{"file_path":"{dir}/src/reminders/mod.rs","content":"//! Overdue invoices and their reminders."}"#,
                        4,
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/jobs.rs","old_string":"jobs![","new_string":"jobs![\n    reminders::daily,"}"#,
                        1,
                    ),
                    Bash(
                        "cargo test reminders",
                        "running 7 tests\n…\ntest result: ok. 7 passed; 0 failed",
                        41,
                    ),
                ],
                reply: "The daily job and the `reminders` table are in; a rerun on the same day sends nothing new (tested). The fee line is next.",
            },
            Turn {
                idle_min: 14,
                prompt: "Go on with the fee.",
                steps: &[
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/reminders/mod.rs","old_string":"// fee","new_string":"let fee = (total_cents * 2 / 100).clamp(500, 5_000);"}"#,
                        2,
                    ),
                    Bash(
                        "cargo test reminders",
                        "running 10 tests\n…\ntest result: ok. 10 passed; 0 failed",
                        39,
                    ),
                ],
                reply: "Reminder 2 adds the fee as an invoice line: 2 % of the open amount, between 5 and 50 EUR. 10 tests pass, including both caps.",
            },
        ],
    },
    Session {
        id: "5e2a8c6d-0f4b-4d7e-f1a5-3c9b6e2d0a4c",
        host: "laptop",
        dir: "personal/dotfiles",
        title: "Shell prompt shows the git branch",
        model: MODEL_SONNET,
        ago_min: 420,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Show the git branch in my zsh prompt, without slowing it down in big repos.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/zsh/prompt.zsh"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/zsh/prompt.zsh","old_string":"PROMPT='%~ %# '","new_string":"autoload -Uz vcs_info\nzstyle ':vcs_info:git:*' formats ' %b'\nprecmd() { vcs_info }\nPROMPT='%~${vcs_info_msg_0_} %# '"}"#,
                    2,
                ),
            ],
            reply: "The prompt shows the branch through `vcs_info`, with the slow checks (staged, unstaged) off, so it stays instant in large repositories.",
        }],
    },
    Session {
        id: "6f3b9d7e-1a5c-4e8f-a2b6-4d0c7f3e1b5d",
        host: "desk",
        dir: "acme/infra",
        title: "Alert on slow checkouts",
        model: MODEL_OPUS,
        ago_min: 190,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Add a Grafana alert when the checkout's p95 goes over 2 s for 10 minutes.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/monitoring/alerts.nix"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/monitoring/alerts.nix","old_string":"rules = [","new_string":"rules = [\n  (latencyRule { route = \"/checkout\"; p95 = \"2s\"; for = \"10m\"; })"}"#,
                    2,
                ),
                Bash("nix flake check", "all checks passed!", 64),
            ],
            reply: "The alert fires when `/checkout`'s p95 stays above 2 s for 10 minutes and goes to #ops. `nix flake check` passes.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c01",
        host: "desk",
        dir: "acme/storefront",
        title: "Search: forgive typos",
        model: MODEL_OPUS,
        ago_min: 8_650,
        turns: &[
            Turn {
                idle_min: 0,
                prompt: "Searching \"sneakres\" finds nothing. Make product search forgive a typo or two.",
                steps: &[
                    Tool(
                        "Read",
                        r#"{"file_path":"{dir}/src/lib/search/query.ts"}"#,
                        1,
                    ),
                    Tool(
                        "Grep",
                        r#"{"pattern":"to_tsquery","path":"{dir}/server"}"#,
                        1,
                    ),
                    Say(
                        "Search is Postgres full text only; `pg_trgm` similarity can back it up when it finds nothing.",
                    ),
                    Tool(
                        "Write",
                        r#"{"file_path":"{dir}/server/migrations/0031_trgm.sql","content":"CREATE EXTENSION IF NOT EXISTS pg_trgm; …"}"#,
                        2,
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/server/search.ts","old_string":"return rows","new_string":"return rows.length ? rows : similar(q)"}"#,
                        2,
                    ),
                    Bash(
                        "npm run test -- search",
                        " ✓ server/search.test.ts (9 tests) 655ms",
                        18,
                    ),
                ],
                reply: "Full-text search runs first; with no hits it falls back to trigram similarity (threshold 0.35), so \"sneakres\" finds sneakers. A migration adds `pg_trgm` and the index.",
            },
            Turn {
                idle_min: 11,
                prompt: "Show \"Did you mean …\" above those results.",
                steps: &[
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/routes/search/+page.svelte","old_string":"{#each results","new_string":"{#if suggestion}<p>Did you mean <a href={suggestion.href}>{suggestion.text}</a>?</p>{/if}\n{#each results"}"#,
                        2,
                    ),
                    Bash(
                        "npm run check",
                        "svelte-check found 0 errors and 0 warnings",
                        14,
                    ),
                ],
                reply: "A fuzzy result set now starts with \"Did you mean sneakers?\", linking to the exact search.",
            },
        ],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c02",
        host: "laptop",
        dir: "acme/billing",
        title: "VAT ID validation",
        model: MODEL_SONNET,
        ago_min: 8_420,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Validate EU VAT IDs when a business customer signs up, offline first (format and checksum).",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/src/customers/signup.rs"}"#,
                    1,
                ),
                Tool(
                    "Write",
                    r#"{"file_path":"{dir}/src/customers/vat.rs","content":"//! EU VAT identification numbers: format and checksum per country."}"#,
                    3,
                ),
                Bash(
                    "cargo test vat",
                    "running 14 tests\n…\ntest result: ok. 14 passed; 0 failed",
                    33,
                ),
            ],
            reply: "Signup checks the VAT ID's format for all 27 countries and the checksum where one exists (DE, IT, NL, PL and 9 more). The VIES lookup can come later behind it.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c03",
        host: "desk",
        dir: "acme/infra",
        title: "CI: cache Nix builds",
        model: MODEL_OPUS,
        ago_min: 7_230,
        turns: &[Turn {
            idle_min: 0,
            prompt: "CI rebuilds everything on every push. Add a binary cache for the Nix builds.",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/.github/workflows/ci.yml"}"#,
                    1,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/.github/workflows/ci.yml","old_string":"- uses: cachix/install-nix-action@v31","new_string":"- uses: cachix/install-nix-action@v31\n- uses: cachix/cachix-action@v16\n  with: { name: acme, authToken: '${{ secrets.CACHIX_TOKEN }}' }"}"#,
                    2,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/flake.nix","old_string":"nixConfig = {","new_string":"nixConfig = {\n  extra-substituters = [ \"https://acme.cachix.org\" ];"}"#,
                    2,
                ),
            ],
            reply: "CI pushes its builds to the `acme` cache and every machine pulls from it (flake `nixConfig`). Add the `CACHIX_TOKEN` secret to the repository and the next run fills the cache; after that a push without Nix changes builds nothing.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c04",
        host: "laptop",
        dir: "personal/dotfiles",
        title: "Git: sign commits with the SSH key",
        model: MODEL_SONNET,
        ago_min: 5_420,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Sign my git commits with my SSH key instead of GPG.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/git/config"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/git/config","old_string":"[commit]\n\tgpgsign = true","new_string":"[gpg]\n\tformat = ssh\n[user]\n\tsigningkey = ~/.ssh/id_ed25519.pub\n[commit]\n\tgpgsign = true"}"#,
                    2,
                ),
                Bash(
                    "git log --show-signature -1",
                    "Good \"git\" signature for demo@example.org with ED25519 key SHA256:Xz…",
                    2,
                ),
            ],
            reply: "Commits are signed with `id_ed25519` now; `allowed_signers` lists the key, so `git log --show-signature` verifies them.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c05",
        host: "desk",
        dir: "acme/storefront",
        title: "Coupon codes ignore case",
        model: MODEL_OPUS,
        ago_min: 4_010,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Customers type coupon codes in lower case and get \"invalid code\". Make them case-insensitive.",
            steps: &[
                Tool("Grep", r#"{"pattern":"findCoupon","path":"{dir}"}"#, 1),
                Tool("Read", r#"{"file_path":"{dir}/server/coupons.ts"}"#, 1),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/server/coupons.ts","old_string":"where code = $1","new_string":"where upper(code) = upper($1)"}"#,
                    2,
                ),
                Bash(
                    "npm run test -- coupons",
                    " ✓ server/coupons.test.ts (5 tests) 301ms",
                    12,
                ),
            ],
            reply: "Codes match regardless of case now, on an index on `upper(code)` so the lookup stays fast.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c06",
        host: "desk",
        dir: "acme/billing",
        title: "Export invoices as CSV",
        model: MODEL_OPUS,
        ago_min: 2_860,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Accounting wants a monthly CSV of all invoices. Add an export endpoint.",
            steps: &[
                Tool("Read", r#"{"file_path":"{dir}/src/api/mod.rs"}"#, 1),
                Tool(
                    "Write",
                    r#"{"file_path":"{dir}/src/api/export.rs","content":"//! GET /export/invoices.csv?month=YYYY-MM"}"#,
                    4,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/api/mod.rs","old_string":".route(\"/invoices\"","new_string":".route(\"/export/invoices.csv\", get(export::invoices))\n.route(\"/invoices\""}"#,
                    1,
                ),
                Bash(
                    "cargo test export",
                    "running 4 tests\n…\ntest result: ok. 4 passed; 0 failed",
                    36,
                ),
                Show(
                    "reminder-email.png",
                    "While I was here: the reminder customers get, as it is sent today.",
                ),
            ],
            reply: "`GET /export/invoices.csv?month=2026-10` streams one row per invoice line (number, date, customer, VAT ID, net, VAT, gross, in EUR with two decimals), for the accounting role only.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c07",
        host: "laptop",
        dir: "acme/storefront",
        title: "Product pages: structured data",
        model: MODEL_SONNET,
        ago_min: 2_720,
        turns: &[Turn {
            idle_min: 0,
            prompt: "Add schema.org Product data to product pages so search results show price and stock.",
            steps: &[
                Tool(
                    "Read",
                    r#"{"file_path":"{dir}/src/routes/product/[slug]/+page.svelte"}"#,
                    1,
                ),
                Tool(
                    "Write",
                    r#"{"file_path":"{dir}/src/lib/seo/product.ts","content":"export function productJsonLd(p) { … }"}"#,
                    3,
                ),
                Tool(
                    "Edit",
                    r#"{"file_path":"{dir}/src/routes/product/[slug]/+page.svelte","old_string":"<svelte:head>","new_string":"<svelte:head>\n  {@html jsonLd(productJsonLd(product))}"}"#,
                    2,
                ),
                Bash("npm run build", "✓ built in 8.02s", 15),
            ],
            reply: "Product pages carry JSON-LD with name, image, price, currency and availability; the rich results test accepts a sample page.",
        }],
    },
    Session {
        id: "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c08",
        host: "desk",
        dir: "acme/infra",
        title: "Slow query on orders",
        model: MODEL_OPUS,
        ago_min: 1_640,
        turns: &[Turn {
            idle_min: 0,
            prompt: "The orders admin page takes 4 seconds. Find the slow query.",
            steps: &[
                Asked {
                    command: "psql \"$STAGING_DB\" -c \"EXPLAIN ANALYZE SELECT * FROM orders WHERE customer_id = 4711 ORDER BY created_at DESC LIMIT 50\"",
                    output: "Limit  (actual time=3812.4..3812.5 rows=50)\n  ->  Sort  (actual time=3812.4..3812.4 rows=50)\n        ->  Seq Scan on orders  (actual time=0.02..3601.7 rows=1840 loops=1)\nExecution Time: 3812.9 ms",
                    wait: 20,
                    secs: 5,
                },
                Say("A sequential scan over 9 million orders: there is no index on `customer_id`."),
                Tool(
                    "Write",
                    r#"{"file_path":"{dir}/migrations/0058_orders_customer_idx.sql","content":"CREATE INDEX CONCURRENTLY orders_customer_created ON orders (customer_id, created_at DESC);"}"#,
                    2,
                ),
            ],
            reply: "The page filtered orders by customer with no index, so every load scanned the table (3.8 s). The migration adds `(customer_id, created_at DESC)`, built concurrently; on a staging copy the query takes 2 ms.",
        }],
    },
];

/// What a live session is doing now.
pub enum Now {
    /// Running its last step.
    Working,
    /// Waiting on the permission prompt of its last step (an `Asked`).
    Asking,
    /// Its turn ended: the reply is in, the owner's turn.
    Done,
}

pub struct Live {
    pub session: Session,
    pub now: Now,
}

/// The sessions open now, on the Now page.
pub const LIVE: &[Live] = &[
    Live {
        session: Session {
            id: "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e",
            host: "desk",
            dir: "acme/storefront",
            title: "Cart badge after removing an item",
            model: MODEL_OPUS,
            ago_min: 14,
            turns: &[Turn {
                idle_min: 0,
                prompt: "The cart badge keeps the old count after removing an item. Fix it and add a test.",
                steps: &[
                    Tool("Grep", r#"{"pattern":"cartCount","path":"{dir}/src"}"#, 2),
                    Tool("Read", r#"{"file_path":"{dir}/src/lib/cart/store.ts"}"#, 1),
                    Say(
                        "`remove()` updates the list but not the derived count, which is cached per page.",
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/src/lib/cart/store.ts","old_string":"export const cartCount = cached(","new_string":"export const cartCount = derived("}"#,
                        2,
                    ),
                    Look("badge-before.png"),
                    Look("badge-after.png"),
                    Say(
                        "The badge follows the list now: 3 before, 2 after. The new test covers it.",
                    ),
                    Bash("npx playwright test cart.spec.ts", "", 60),
                ],
                reply: "",
            }],
        },
        now: Now::Working,
    },
    Live {
        session: Session {
            id: "8b5d1f9a-3c7e-4a0b-c4d8-6f2e9b5a3d7f",
            host: "desk",
            dir: "acme/billing",
            title: "Late fees: run the migration",
            model: MODEL_OPUS,
            ago_min: 22,
            turns: &[Turn {
                idle_min: 0,
                prompt: "Run the reminders migration on the dev database and seed two overdue invoices to try it.",
                steps: &[
                    Tool(
                        "Read",
                        r#"{"file_path":"{dir}/migrations/0042_reminders.sql"}"#,
                        1,
                    ),
                    Tool(
                        "Write",
                        r#"{"file_path":"{dir}/scripts/seed_overdue.sql","content":"INSERT INTO invoices …"}"#,
                        2,
                    ),
                    Asked {
                        command: "sqlx migrate run --database-url $DATABASE_URL",
                        output: "",
                        wait: 0,
                        secs: 0,
                    },
                ],
                reply: "",
            }],
        },
        now: Now::Asking,
    },
    Live {
        session: Session {
            id: "9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a",
            host: "laptop",
            dir: "personal/plant-monitor",
            title: "Calibrate the moisture sensor",
            model: MODEL_SONNET,
            ago_min: 31,
            turns: &[Turn {
                idle_min: 0,
                prompt: "The moisture readings sit between 41 and 58 % whatever the soil does. Help me calibrate the sensor.",
                steps: &[
                    Tool(
                        "Read",
                        r#"{"file_path":"{dir}/firmware/src/moisture.cpp"}"#,
                        1,
                    ),
                    Tool("Read", r#"{"file_path":"{dir}/server/readings.py"}"#, 1),
                    Show(
                        "moisture-raw.csv",
                        "Yesterday's raw values next to the percent the firmware made of them.",
                    ),
                    Show("drip-alarm.wav", "What the alarm would sound like at 30 %."),
                ],
                reply: "The firmware maps the raw value with fixed bounds (1 200 to 3 400) from the datasheet; a capacitive sensor needs its own.\n\nTo calibrate: put the sensor in dry soil and in a glass of water and tell me the raw values the serial log shows (`raw=…`). I'll put them in `config.yaml` per sensor.",
            }],
        },
        now: Now::Done,
    },
    Live {
        session: Session {
            id: "0d7f3b1c-5e9a-4c2d-e6fa-8b4a1d7c5f9b",
            host: "laptop",
            dir: "acme/infra",
            title: "Staging: NixOS 26.05",
            model: MODEL_OPUS,
            ago_min: 8,
            turns: &[Turn {
                idle_min: 0,
                prompt: "Move staging to NixOS 26.05 and list what changes for us.",
                steps: &[
                    Tool("Read", r#"{"file_path":"{dir}/flake.nix"}"#, 1),
                    Tool(
                        "WebFetch",
                        r#"{"url":"https://nixos.org/manual/nixos/stable/release-notes"}"#,
                        4,
                    ),
                    Agent(
                        "Explore",
                        "Find options the release removed",
                        "We are moving staging from NixOS 25.11 to 26.05.\n\nGo through `hosts/staging/` and `modules/` and check **every option we set** against the 26.05 release notes. I need:\n\n1. options that are gone or renamed, with the file and line where we set them,\n2. options whose default changed in a way that matters for a web server,\n3. nothing else: no style remarks, no refactoring.\n\nDo not change any file. Report under 200 words.",
                        None,
                    ),
                    Agent(
                        "Explore",
                        "List what we pin by hand",
                        "List every package we pin or override by hand in this repository (overlays, `packageOverrides`, pinned inputs in `flake.nix`), with the reason if a comment or a commit says one. Say for each whether 26.05 already has that version or a newer one.",
                        None,
                    ),
                    Agent(
                        "general-purpose",
                        "Build our overlays on 26.05",
                        "Build each of our overlays against nixos-26.05 and fix what breaks, one at a time:\n\n- `overlays/postgres.nix`\n- `overlays/exporter.nix`\n- `overlays/grafana.nix`\n\nBuild with `nix build .#checks.x86_64-linux.overlays`. If one fails for a reason you do not see within a few minutes, hand it to an Explore agent and go on with the next. Commit nothing.",
                        None,
                    ),
                    Does(
                        "Find options the release removed",
                        "Glob",
                        r#"{"pattern": "{dir}/hosts/staging/**/*.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Find options the release removed",
                        "Read",
                        r#"{"file_path": "{dir}/hosts/staging/default.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Find options the release removed",
                        "Read",
                        r#"{"file_path": "{dir}/hosts/staging/network.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Find options the release removed",
                        "Read",
                        r#"{"file_path": "{dir}/modules/nginx.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "List what we pin by hand",
                        "Grep",
                        r#"{"pattern": "overrideAttrs|packageOverrides", "path": "{dir}"}"#,
                        "",
                        2,
                    ),
                    Does(
                        "List what we pin by hand",
                        "Read",
                        r#"{"file_path": "{dir}/overlays/postgres.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "List what we pin by hand",
                        "Read",
                        r#"{"file_path": "{dir}/overlays/exporter.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Find options the release removed",
                        "WebFetch",
                        r#"{"url": "https://nixos.org/manual/nixos/stable/release-notes", "prompt": "removed and renamed options"}"#,
                        "",
                        6,
                    ),
                    Does(
                        "Build our overlays on 26.05",
                        "Read",
                        r#"{"file_path": "{dir}/overlays/postgres.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Build our overlays on 26.05",
                        "Bash",
                        r#"{"command": "nix build .#checks.x86_64-linux.overlays --keep-going 2>&1 | tail -20", "description": "Build all overlays against 26.05"}"#,
                        "error: builder for '/nix/store/8a…-postgresql-17.4.drv' failed with exit code 1;\n       last 3 log lines:\n       > patching file src/port/snprintf.c\n       > Hunk #2 FAILED at 1184.\n       > 1 out of 2 hunks FAILED\nexporter: ok\ngrafana: ok",
                        74,
                    ),
                    Does(
                        "Find options the release removed",
                        "Grep",
                        r#"{"pattern": "statusPage|useDHCP|enableACME", "path": "{dir}/modules"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Find options the release removed",
                        "Bash",
                        r#"{"command": "nix eval .#nixosConfigurations.staging.options.services.nginx --apply builtins.attrNames", "description": "List the nginx options 26.05 knows"}"#,
                        "[ \"additionalModules\" \"appendConfig\" \"clientMaxBodySize\" \"commonHttpConfig\" \"enable\" \"status\" \"virtualHosts\" … ]",
                        9,
                    ),
                    Back(
                        "Find options the release removed",
                        "Two options we set are gone, one default changed.\n\n| Option | Where | Now |\n| --- | --- | --- |\n| `services.nginx.statusPage` | `modules/nginx.nix:14` | `services.nginx.status.enable` |\n| `networking.useDHCP` | `hosts/staging/network.nix:6` | set per interface |\n\n**Default that matters:** `services.nginx` now sends HTTP/3 by default. Our firewall opens only TCP 443, so clients fall back to HTTP/2; open UDP 443 if you want it.\n\nEverything else we set (41 options in 9 files) exists unchanged in 26.05.",
                    ),
                    Does(
                        "List what we pin by hand",
                        "Bash",
                        r#"{"command": "git log --oneline -- overlays/ | head", "description": "See why each pin was made"}"#,
                        "3f1c2ab pin the exporter until the label fix is released\n9be0d17 postgres: carry the snprintf patch\n77a01c4 grafana 11 for the new alerting",
                        1,
                    ),
                    Agent(
                        "Explore",
                        "Why does the postgres overlay fail",
                        "`overlays/postgres.nix` applies `snprintf.patch` to postgresql 17.4 and the second hunk fails on 26.05 (17.6 there). Find out whether upstream has the fix already, so that the patch can go, or what the hunk has to look like now. Read only.",
                        Some("Build our overlays on 26.05"),
                    ),
                    Does(
                        "Why does the postgres overlay fail",
                        "Read",
                        r#"{"file_path": "{dir}/overlays/patches/snprintf.patch"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Why does the postgres overlay fail",
                        "WebFetch",
                        r#"{"url": "https://www.postgresql.org/docs/release/17.6/", "prompt": "snprintf fixes"}"#,
                        "",
                        5,
                    ),
                    Does(
                        "Build our overlays on 26.05",
                        "Read",
                        r#"{"file_path": "{dir}/overlays/exporter.nix"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "List what we pin by hand",
                        "Bash",
                        r#"{"command": "nix eval nixpkgs/nixos-26.05#grafana.version", "description": "Ask 26.05 for grafana's version"}"#,
                        "\"12.3.1\"",
                        4,
                    ),
                    Back(
                        "List what we pin by hand",
                        "Three packages are pinned by hand; only postgres still needs it.\n\n- **postgres** 17.4, `overlays/postgres.nix`: carries `snprintf.patch`. 26.05 has 17.6.\n- **exporter** 0.16.0, `overlays/exporter.nix`: pinned \"until the label fix is released\". It is, in 0.17.1, which 26.05 has. The pin can go.\n- **grafana** 11.6, `overlays/grafana.nix`: pinned for the new alerting. 26.05 has 12.3.1. The pin can go.",
                    ),
                    Tell(
                        "Build our overlays on 26.05",
                        "Another agent found that the exporter's label fix is released: 26.05 has 0.17.1. Drop our pin instead of building the old version, and check that it still builds.",
                    ),
                    Does(
                        "Build our overlays on 26.05",
                        "Edit",
                        r#"{"file_path": "{dir}/overlays/exporter.nix", "old_string": "0.16.0", "new_string": "0.17.1"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Why does the postgres overlay fail",
                        "Grep",
                        r#"{"pattern": "pg_vsnprintf", "path": "{dir}/overlays"}"#,
                        "",
                        1,
                    ),
                    Does(
                        "Build our overlays on 26.05",
                        "Bash",
                        r#"{"command": "nix build .#checks.x86_64-linux.overlays.exporter", "description": "Build the exporter without its pin"}"#,
                        "",
                        31,
                    ),
                    Tool(
                        "Edit",
                        r#"{"file_path":"{dir}/flake.nix","old_string":"nixos-25.11","new_string":"nixos-26.05"}"#,
                        30,
                    ),
                ],
                reply: "",
            }],
        },
        now: Now::Working,
    },
];

/// A note to seed: kind, project (None: the whole workspace), the session
/// that wrote it (an id of [`HISTORY`]), minutes ago, and its operation as
/// `knowledge::NoteOp` JSON.
pub struct Note {
    pub workspace: &'static str,
    pub project: Option<&'static str>,
    pub by: Option<&'static str>,
    pub ago_min: i64,
    pub op: &'static str,
}

/// The storefront's progress before the week: an entry for each piece of
/// work on each page, more than one page of the feed holds.
pub const PAGES: &[&str] = &[
    "Home page",
    "Category page",
    "Product page",
    "Cart",
    "Checkout",
    "Order history",
    "Search results",
    "Wishlist",
    "Account settings",
    "Gift cards",
    "Returns form",
    "Store finder",
    "Newsletter form",
];
/// The pieces of work: a title after the page's name, and what came of it.
pub const WORK: &[(&str, &str)] = &[
    (
        "strings moved to the message files",
        "German and Czech are complete.",
    ),
    (
        "reachable by keyboard alone",
        "Focus order follows the reading order; axe finds nothing.",
    ),
    (
        "images served as AVIF",
        "With a JPEG fallback; 60 % fewer bytes on a cold load.",
    ),
    (
        "tokens instead of hex colours",
        "Dark mode follows by itself now.",
    ),
    (
        "loads its data in one request",
        "The three calls are one route; the skeleton stays under 200 ms.",
    ),
    (
        "layout holds at 320 px",
        "No sideways scroll on the smallest phone we test.",
    ),
    (
        "empty state says what to do next",
        "Wording agreed with support.",
    ),
    (
        "errors say what failed",
        "And offer Retry where the request can be sent again.",
    ),
    (
        "covered by an end-to-end test",
        "It runs in CI on every branch.",
    ),
    (
        "moved to Svelte 5 runes",
        "No behaviour changed; the bundle is 4 kB smaller.",
    ),
];

pub const NOTES: &[Note] = &[
    Note {
        workspace: "acme",
        project: None,
        by: None,
        ago_min: 10_000,
        op: r#"{"op":"remember","title":"Run project tooling through direnv","summary":"Every repo has a flake dev shell: direnv exec . <command>","body":"Every repository here has a Nix flake with a dev shell. Run tests, linters and builds through it: `direnv exec . npm test`, `direnv exec . cargo test`. Outside it the versions differ from CI."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("storefront"),
        by: Some("5f1c2a90-3b7e-4c1d-9a51-0d2e8f6b7c11"),
        ago_min: 9_700,
        op: r#"{"op":"remember","title":"Checkout tax: per shipping country, rounded like the receipt","summary":"taxFor(country, subtotal) in src/lib/tax.ts; formatMoney rounds half to even","body":"Tax depends on the **shipping** country, not the billing one: `taxFor(country, subtotal)` in `src/lib/tax.ts`. Every amount the customer sees goes through `formatMoney()` (half to even, to the cent), so the order summary and the receipt never disagree."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("billing"),
        by: Some("c2e7f4b8-1d6a-4e3f-8c90-5b2a7d1e9f03"),
        ago_min: 8_350,
        op: r#"{"op":"remember","title":"Money is integer cents, never f64","summary":"Lines and totals are i64 cents; round per line, sum the cents","body":"Invoice lines and totals are `i64` cents. Round each line once, then sum the cents; never sum floating-point amounts (a customer was charged a cent too much, fixed 2026-11-02)."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("infra"),
        by: Some("0b9e3c7a-5f21-4d8e-a6b4-2e8c1f7d5a64"),
        ago_min: 7_000,
        op: r#"{"op":"remember","title":"Staging deploys need the VPN; production only from CI","summary":"deploy .#staging from a laptop on the VPN; production through the pipeline","body":"`deploy .#staging` works from a machine on the office VPN. Production is deployed only by the CI pipeline after review; never deploy it by hand."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("storefront"),
        by: Some("e6a1b5d9-2c4f-4e7a-9b38-7d3f0c1a8e86"),
        ago_min: 5_700,
        op: r#"{"op":"issue_add","title":"Cart badge keeps the old count after removing an item","priority":"high","body":"Remove an item from the cart: the list updates, the badge in the header does not until a reload. Probably the cached `cartCount`."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("storefront"),
        by: None,
        ago_min: 4_300,
        op: r#"{"op":"issue_add","title":"Category pages load every product image at once","priority":"normal","body":"6 MB on a cold load of a category page; lazy-load below the fold."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("billing"),
        by: Some("f7b2c8e3-9d5a-4b1c-8e62-3a9f1d7c0b97"),
        ago_min: 4_520,
        op: r#"{"op":"issue_add","title":"Late-fee reminders: send on day 7 and day 14","priority":"normal","body":"See [[billing--late-fee-reminders]]. Reminder 2 adds the fee."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("infra"),
        by: None,
        ago_min: 3_100,
        op: r#"{"op":"issue_add","title":"Move Postgres backups to the new bucket","priority":"normal","body":"The old bucket's retention ends this month."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("infra"),
        by: None,
        ago_min: 400,
        op: r#"{"op":"issue_add","title":"Upgrade staging to NixOS 26.05","priority":"low","body":"Then production after a week on staging."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("billing"),
        by: Some("f7b2c8e3-9d5a-4b1c-8e62-3a9f1d7c0b97"),
        ago_min: 4_500,
        op: r##"{"op":"doc_write","slug":"billing--late-fee-reminders","title":"Late-fee reminders: design","body":"# Late-fee reminders: design\n\nAgreed 2026-11-04.\n\n## 1. When\n\nA daily job picks invoices **7** and **14** days past `due_at` without a reminder of that step.\n\n## 2. What\n\n| Step | Mail | Fee |\n| --- | --- | --- |\n| 1 (day 7) | a friendly nudge with the payment link | none |\n| 2 (day 14) | the second reminder | 2 % of the open amount, 5 to 50 EUR, as a new line |\n\n## 3. Never twice\n\nA `reminders` table (invoice, step, sent_at) with a unique key on (invoice, step): a rerun of the job sends nothing new.\n\n## 4. Open\n\n- Customers on a payment plan are skipped until the plan ends.\n"}"##,
    },
    Note {
        workspace: "acme",
        project: Some("storefront"),
        by: Some("5f1c2a90-3b7e-4c1d-9a51-0d2e8f6b7c11"),
        ago_min: 9_640,
        op: r#"{"op":"progress","text":"Checkout shows tax in the order summary\n\nPer shipping country, rounded like the receipt; tests pass."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("billing"),
        by: Some("c2e7f4b8-1d6a-4e3f-8c90-5b2a7d1e9f03"),
        ago_min: 8_330,
        op: r#"{"op":"progress","text":"Invoice totals sum integer cents\n\nThe one-cent drift is gone; a regression test holds the customer's lines."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("storefront"),
        by: Some("e6a1b5d9-2c4f-4e7a-9b38-7d3f0c1a8e86"),
        ago_min: 5_700,
        op: r#"{"op":"progress","text":"cart.spec.ts reliable\n\n20 runs in a row pass; it waits for the rows before clicking."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("infra"),
        by: Some("2b9d5f3a-7c1e-4a4b-c8d2-0f6e3b9a7d19"),
        ago_min: 2_960,
        op: r#"{"op":"progress","text":"Backups go to the new bucket\n\nLast night's snapshot restores (412 MiB, 21 s)."}"#,
    },
    Note {
        workspace: "acme",
        project: Some("billing"),
        by: Some("4d1f7b5c-9e3a-4c6d-e0f4-2b8a5d1c9f3b"),
        ago_min: 1_400,
        op: r#"{"op":"progress","text":"Late-fee reminders implemented\n\nDaily job, reminders table, the fee line with both caps; 10 tests. The migration still has to run on dev."}"#,
    },
    Note {
        workspace: "personal",
        project: Some("plant-monitor"),
        by: Some("8a3d6e21-94c0-4f8b-b2e7-1c5a9d0f3e42"),
        ago_min: 8_900,
        op: r#"{"op":"remember","title":"Sensors report every 10 minutes over MQTT","summary":"Topic plants/<name>/reading; the ESP32 sleeps in between","body":"Each sensor publishes to `plants/<name>/reading` every 10 minutes (moisture raw value, battery %) and deep-sleeps in between. The server stores raw values; calibration happens server-side."}"#,
    },
    Note {
        workspace: "personal",
        project: Some("plant-monitor"),
        by: None,
        ago_min: 60,
        op: r#"{"op":"issue_add","title":"Calibrate the moisture sensor in dry and wet soil","priority":"normal","body":"Readings sit between 41 and 58 % whatever the soil does."}"#,
    },
    Note {
        workspace: "personal",
        project: Some("dotfiles"),
        by: None,
        ago_min: 6_500,
        op: r#"{"op":"issue_add","title":"Prompt is slow in large git repos","priority":"low","body":"Noticed in the monorepo at work."}"#,
    },
    Note {
        workspace: "personal",
        project: Some("plant-monitor"),
        by: Some("8a3d6e21-94c0-4f8b-b2e7-1c5a9d0f3e42"),
        ago_min: 8_800,
        op: r##"{"op":"doc_write","slug":"plant-monitor--wiring","title":"Plant monitor: wiring and topics","body":"# Plant monitor: wiring and topics\n\n- ESP32-C3, capacitive soil sensor on GPIO 2 (ADC), powered from GPIO 4 only while reading.\n- 18650 cell, voltage divider on GPIO 3.\n- MQTT: `plants/<name>/reading` (JSON: raw, battery_pct), retained `plants/<name>/config`.\n"}"##,
    },
];

/// A file of a chat: attached to a prompt, or looked at or shown by Claude.
pub struct File {
    pub name: &'static str,
    pub bytes: &'static [u8],
    /// The session it was attached in (one of [`HISTORY`] or [`LIVE`]).
    pub session: &'static str,
    /// Minutes before now it was uploaded.
    pub ago_min: i64,
    /// Whether the session's machine fetched it.
    pub sent: bool,
    /// Kept past the retention.
    pub pinned: bool,
    pub source: Source,
}

impl File {
    /// The start of its digest, so it is the same at every start.
    pub fn id(&self) -> String {
        let digest = ring::digest::digest(&ring::digest::SHA256, self.bytes);
        let mut hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        hex.truncate(crate::attachments::ID_LEN);
        hex
    }
}

/// The file of [`FILES`] with this name.
pub fn file(name: &str) -> Option<&'static File> {
    FILES.iter().find(|f| f.name == name)
}

macro_rules! file {
    ($name:literal, $session:literal, $ago:literal, $sent:literal, $pinned:literal) => {
        file!($name, $session, $ago, $sent, $pinned, Source::Panel)
    };
    ($name:literal, $session:literal, $ago:literal, $sent:literal, $pinned:literal, $source:expr) => {
        File {
            name: $name,
            bytes: include_bytes!(concat!("files/", $name)),
            session: $session,
            ago_min: $ago,
            sent: $sent,
            pinned: $pinned,
            source: $source,
        }
    };
}

/// What Files holds: pictures of every shape (wide, tall, small, a
/// photo), two short videos, a recording and a document, all drawn or
/// generated for the demo (`docs/development.md` §4 says how).
pub const FILES: &[File] = &[
    file!(
        "badge-before.png",
        "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e",
        2,
        false,
        false,
        Source::Seen
    ),
    file!(
        "badge-after.png",
        "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e",
        1,
        false,
        false,
        Source::Seen
    ),
    file!(
        "moisture-raw.csv",
        "9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a",
        7,
        false,
        false,
        Source::Shown
    ),
    file!(
        "drip-alarm.wav",
        "9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a",
        6,
        false,
        false,
        Source::Shown
    ),
    file!(
        "cart-badge.png",
        "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e",
        13,
        true,
        false
    ),
    file!(
        "sensor-readout.webm",
        "9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a",
        30,
        true,
        false
    ),
    file!(
        "voice-note.wav",
        "3c0e6a4b-8d2f-4b5c-d9e3-1a7f4c0b8e2a",
        2_470,
        false,
        false
    ),
    file!(
        "favicon.png",
        "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c07",
        2_710,
        true,
        true
    ),
    file!(
        "invoices-march.csv",
        "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c06",
        2_850,
        true,
        false
    ),
    file!(
        "reminder-email.png",
        "a1b2c3d4-0e1f-4a2b-8c3d-4e5f6a7b8c06",
        2_852,
        false,
        false,
        Source::Shown
    ),
    file!(
        "whiteboard.jpg",
        "f7b2c8e3-9d5a-4b1c-8e62-3a9f1d7c0b97",
        4_580,
        true,
        true
    ),
    file!(
        "cart-e2e.webm",
        "e6a1b5d9-2c4f-4e7a-9b38-7d3f0c1a8e86",
        5_780,
        true,
        false
    ),
    file!(
        "checkout-summary.png",
        "5f1c2a90-3b7e-4c1d-9a51-0d2e8f6b7c11",
        9_780,
        true,
        false
    ),
];

/// Issues closed later: their title, minutes ago, the session that closed it.
pub const CLOSED: &[(&str, i64, &str)] = &[
    (
        "Category pages load every product image at once",
        4_150,
        "1a8c4e2f-6b9d-4f3a-b7c1-9e5d2a8f6c08",
    ),
    (
        "Move Postgres backups to the new bucket",
        2_960,
        "2b9d5f3a-7c1e-4a4b-c8d2-0f6e3b9a7d19",
    ),
    (
        "Prompt is slow in large git repos",
        410,
        "5e2a8c6d-0f4b-4d7e-f1a5-3c9b6e2d0a4c",
    ),
];

/// A report the demo publishes.
pub struct DemoReport {
    pub workspace: &'static str,
    pub slug: &'static str,
    pub project: Option<&'static str>,
    pub title: &'static str,
    pub summary: &'static str,
    /// Minutes ago it was published.
    pub ago: i64,
    /// Days ago it was made, for one imported from an older file; None:
    /// made when it was published.
    pub made: Option<i64>,
    pub archived: bool,
    /// Its body (HTML); None: a paragraph from the summary.
    pub body: Option<&'static str>,
}

/// The reports, over five months and every project, so the Reports table
/// has pages, projects and periods to filter by; a few imported (made
/// long before they were published) and two archived.
pub const REPORTS: &[DemoReport] = &[
    DemoReport {
        workspace: "acme",
        slug: "dependency-audit--2026-11",
        project: None,
        title: "Dependency audit, November 2026",
        summary: "Three repositories, 412 dependencies: two to update this week, one to replace.",
        ago: 2200,
        made: None,
        archived: false,
        body: Some(REPORT_BODY),
    },
    DemoReport {
        workspace: "acme",
        slug: "checkout-latency-where-the-900-ms-go",
        project: Some("storefront"),
        title: "Checkout latency: where the 900 ms go",
        summary: "The p95 of the checkout call by span: 610 ms in the tax service, 180 ms in two serial cart reads; three fixes, ranked.",
        ago: 4450,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "image-resizer-memory-leak-found",
        project: Some("storefront"),
        title: "Image resizer memory leak, found",
        summary: "The resizer's worker grows 40 MB per thousand images: a cached decoder is never freed; the patch and a soak test.",
        ago: 9140,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "search-relevance-before-and-after-the-synonym-list",
        project: Some("storefront"),
        title: "Search relevance before and after the synonym list",
        summary: "Clicks on the first three results rose from 31 % to 38 % over two weeks; the losers are searches by SKU.",
        ago: 15880,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "cart-abandonment-by-step-october",
        project: Some("storefront"),
        title: "Cart abandonment by step, October",
        summary: "Most carts are left at shipping options (44 %), not at payment; the express option is shown too late.",
        ago: 27660,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "storefront-bundle-size-audit",
        project: Some("storefront"),
        title: "Storefront bundle size audit",
        summary: "1.9 MB of JavaScript on the product page, 1.1 MB of it the chart library used on one admin screen.",
        ago: 38940,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "accessibility-pass-of-the-product-page",
        project: Some("storefront"),
        title: "Accessibility pass of the product page",
        summary: "23 findings: the variant picker is not reachable by keyboard, eight images lack text, contrast fails on the sale badge.",
        ago: 59740,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "a-b-test-the-free-shipping-banner",
        project: Some("storefront"),
        title: "A/B test: the free-shipping banner",
        summary: "The banner lifted orders over 50 by 6 % and cut the average basket by 2 %; keep it for the holidays only.",
        ago: 83610,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "invoice-rounding-differences-across-currencies",
        project: Some("billing"),
        title: "Invoice rounding differences across currencies",
        summary: "Rounding per line instead of per invoice leaves 0.01 to 0.03 off in 4 % of the invoices in CZK and HUF.",
        ago: 3680,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "failed-payment-retries-what-the-schedule-costs",
        project: Some("billing"),
        title: "Failed payment retries: what the schedule costs",
        summary: "Retrying on day 1, 3 and 7 recovers 61 % of the failed payments; a fourth try on day 14 adds 2 %.",
        ago: 13210,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "billing-database-index-review",
        project: Some("billing"),
        title: "Billing database: index review",
        summary: "Four unused indexes cost 9 GB and slow the nightly run; two missing ones explain the slow invoice search.",
        ago: 23060,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "tax-rate-sources-compared",
        project: Some("billing"),
        title: "Tax rate sources compared",
        summary: "Two providers against the official tables for 31 countries: one was wrong for Slovakia for 11 days.",
        ago: 49370,
        made: None,
        archived: true,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "dunning-emails-opens-and-recoveries",
        project: Some("billing"),
        title: "Dunning emails: opens and recoveries",
        summary: "The second reminder is opened by 58 % and recovers most; the third mostly brings cancellations.",
        ago: 70660,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "subscription-churn-by-plan-q3",
        project: Some("billing"),
        title: "Subscription churn by plan, Q3",
        summary: "Churn is 2.1 % a month on Starter and 0.6 % on Team; most Starter cancellations come in the second month.",
        ago: 105720,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "kubernetes-node-costs-last-90-days",
        project: Some("infra"),
        title: "Kubernetes node costs, last 90 days",
        summary: "The cluster costs 4 100 a month; a third of the nodes run under 20 % CPU and could be one size smaller.",
        ago: 1530,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "postgres-failover-drill-results",
        project: Some("infra"),
        title: "Postgres failover drill, results",
        summary: "Failover took 41 s against a 60 s target; two services held stale connections for another 3 minutes.",
        ago: 11850,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "alert-noise-review-40-alerts-12-worth-keeping",
        project: Some("infra"),
        title: "Alert noise review: 40 alerts, 12 worth keeping",
        summary: "Over a month 40 alerts fired 1 900 times; 12 ever led to action, 9 can become dashboard panels.",
        ago: 20860,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "backup-restore-times-by-service",
        project: Some("infra"),
        title: "Backup restore times by service",
        summary: "Every service restores within its target except search, whose 380 GB index takes 2 h 40 min.",
        ago: 33320,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "tls-certificate-inventory",
        project: Some("infra"),
        title: "TLS certificate inventory",
        summary: "61 certificates on 9 hosts; three are renewed by hand and one expires in 19 days.",
        ago: 44690,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "ci-minutes-where-they-go",
        project: Some("infra"),
        title: "CI minutes: where they go",
        summary: "72 % of the CI minutes are the end-to-end suite on every push; running it on merge only saves 30 000 minutes a month.",
        ago: 65300,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "log-retention-against-storage-cost",
        project: Some("infra"),
        title: "Log retention against storage cost",
        summary: "Keeping debug logs 30 days instead of 90 cuts storage by 58 %; audit logs stay at a year.",
        ago: 95340,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "incident-review-the-14-minute-checkout-outage",
        project: Some("infra"),
        title: "Incident review: the 14 minute checkout outage",
        summary: "A config push removed the payment provider's allow-list entry; detection took 9 of the 14 minutes.",
        ago: 126840,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "q4-roadmap-risks",
        project: None,
        title: "Q4 roadmap risks",
        summary: "Five items at risk, two of them blocked on the payment provider; the search rewrite should move to Q1.",
        ago: 7260,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "on-call-load-per-person-2026",
        project: None,
        title: "On-call load per person, 2026",
        summary: "Pages per person range from 3 to 41 a month; the billing rotation carries most nights.",
        ago: 30640,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "vendor-contracts-renewing-in-q1",
        project: None,
        title: "Vendor contracts renewing in Q1",
        summary: "Seven contracts renew between January and March; two have a 90-day notice already running.",
        ago: 54750,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "security-questionnaire-answers-northwind-deal",
        project: None,
        title: "Security questionnaire answers, Northwind deal",
        summary: "142 questions answered from existing policies; 6 need a decision, mostly on data residency.",
        ago: 75480,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "acme",
        slug: "hiring-pipeline-numbers",
        project: None,
        title: "Hiring pipeline numbers",
        summary: "Applicants to offers by role over the year: 1 in 60 for backend, 1 in 25 for support.",
        ago: 136900,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "shell-startup-time-640-ms-to-90-ms",
        project: Some("dotfiles"),
        title: "Shell startup time: 640 ms to 90 ms",
        summary: "Version managers loaded eagerly took 480 ms; loading them on first use brings a new shell to 90 ms.",
        ago: 5960,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "neovim-plugin-audit",
        project: Some("dotfiles"),
        title: "Neovim plugin audit",
        summary: "58 plugins, 14 unused for a month, 3 replaced by built-in features since 0.10.",
        ago: 24570,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "which-machines-still-run-the-old-config",
        project: Some("dotfiles"),
        title: "Which machines still run the old config",
        summary: "Two of five machines still load the old prompt; one of them has not pulled since August.",
        ago: 52640,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "soil-sensor-drift-over-six-weeks",
        project: Some("plant-monitor"),
        title: "Soil sensor drift over six weeks",
        summary: "The capacitive sensors drift 4 to 9 points in six weeks; recalibrating monthly keeps them within 2.",
        ago: 10140,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "battery-life-of-the-sensor-nodes",
        project: Some("plant-monitor"),
        title: "Battery life of the sensor nodes",
        summary: "Waking every 10 minutes gives 71 days on two AA cells; every 30 minutes, about 7 months.",
        ago: 42060,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "watering-schedule-against-humidity",
        project: Some("plant-monitor"),
        title: "Watering schedule against humidity",
        summary: "The basil wants water every 2.5 days in summer and every 5 in winter; the fixed schedule overwaters it.",
        ago: 88040,
        made: None,
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "laptop-buying-guide-under-1-500",
        project: None,
        title: "Laptop buying guide, under 1 500",
        summary: "Six laptops compared on battery, screen and repairability; two worth buying, one only on sale.",
        ago: 63370,
        made: Some(120),
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "home-network-speed-by-room",
        project: None,
        title: "Home network speed by room",
        summary: "Wired 940 Mbit/s, the study 610, the bedroom 85 through two walls; a second access point fixes it.",
        ago: 63370,
        made: Some(150),
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "bike-against-tram-time-and-cost",
        project: None,
        title: "Bike against tram: time and cost",
        summary: "The bike is 9 minutes faster door to door and pays for itself in 14 months against the tram pass.",
        ago: 63370,
        made: Some(180),
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "energy-use-of-the-home-server",
        project: None,
        title: "Energy use of the home server",
        summary: "The server draws 38 W idle, 290 kWh a year; spinning the disks down saves a third.",
        ago: 63370,
        made: Some(210),
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "reading-list-2026",
        project: None,
        title: "Reading list, 2026",
        summary: "Twenty-two books started, seventeen finished; the notes of the eight worth rereading.",
        ago: 63370,
        made: Some(240),
        archived: true,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "running-shoes-compared",
        project: None,
        title: "Running shoes compared",
        summary: "Four pairs over 300 km each: wear, comfort and price per kilometre.",
        ago: 63370,
        made: Some(270),
        archived: false,
        body: None,
    },
    DemoReport {
        workspace: "personal",
        slug: "tax-return-checklist-2026",
        project: None,
        title: "Tax return checklist 2026",
        summary: "What to gather and by when: the forms, the deductions that apply, and the two deadlines.",
        ago: 17780,
        made: None,
        archived: false,
        body: None,
    },
];

/// The first report's body, a real one: a table and lists to look at.
const REPORT_BODY: &str = r#"<p class="lead">Three repositories, 412 direct and transitive dependencies. Two need an update this week; one should be replaced.</p>
<h2>Summary</h2>
<table>
<thead><tr><th>Repository</th><th>Dependencies</th><th>Outdated</th><th>Advisories</th></tr></thead>
<tbody>
<tr><td>storefront</td><td>286</td><td>14</td><td>1 (moderate)</td></tr>
<tr><td>billing</td><td>97</td><td>3</td><td>0</td></tr>
<tr><td>infra</td><td>29</td><td>1</td><td>1 (low)</td></tr>
</tbody>
</table>
<h2>Act this week</h2>
<ol>
<li><strong>storefront</strong>: the image resizer pulls an XML parser with a moderate advisory; the fixed version is a patch release.</li>
<li><strong>infra</strong>: the monitoring exporter is two minors behind and misses the p95 metric the new alert uses.</li>
</ol>
<h2>Replace</h2>
<p>The date library in billing is unmaintained since 2024; the standard library and <code>time</code> cover what we use.</p>"#;

/// An instruction or a skill of the harness, with what happened to it.
pub struct Harness {
    pub kind: Kind,
    /// None: for everywhere.
    pub workspace: Option<&'static str>,
    pub name: &'static str,
    /// Minutes before now, and what happened then; the oldest first.
    pub steps: &'static [(i64, HarnessStep)],
}

pub enum HarnessStep {
    /// A version is written, on the one published then: where it came
    /// from, its note, its files as (path, content, whether it may run).
    Draft {
        from: (OriginKind, &'static str),
        note: &'static str,
        files: &'static [(&'static str, &'static [u8], bool)],
    },
    /// The version of that number is published.
    Publish(u32),
    /// The version of that number is rejected.
    Reject(u32),
    /// The version of that number is taken back by who made it.
    Withdraw(u32),
    /// The entry is removed.
    Remove,
}

use HarnessStep::{Draft, Publish, Reject, Remove, Withdraw};

/// The demo's panel is opened with the hub's own token: what it writes
/// and decides is that token's.
pub const HARNESS_OWNER: &str = HUBS_TOKEN;
const FROM_PANEL: (OriginKind, &str) = (OriginKind::Panel, HARNESS_OWNER);

const COMMITS_1: &str = concat!(
    "# Commit messages\n",
    "\n",
    "A subject line of at most 72 characters, in the imperative. A body only\n",
    "when the subject does not say why.\n",
);

const COMMITS_2: &str = concat!(
    "# Commit messages\n",
    "\n",
    "- The subject: `<type>(<scope>): <what changed>`, at most 72 characters,\n",
    "  in the imperative. Types: feat, fix, docs, refactor, test, chore.\n",
    "- A body only when the subject does not say why.\n",
);

const COMMITS_3: &str = concat!(
    "# Commit messages\n",
    "\n",
    "- The subject: `<type>(<scope>): <what changed>`, at most 72 characters,\n",
    "  in the imperative. Types: feat, fix, docs, refactor, test, chore.\n",
    "- A body only when the subject does not say why.\n",
    "- Never commit unless asked to: show the message and wait.\n",
);

const STOREFRONT_TESTS: &str = concat!(
    "---\n",
    "paths:\n",
    "  - \"storefront/src/**/*.ts\"\n",
    "  - \"storefront/src/**/*.svelte\"\n",
    "---\n",
    "\n",
    "# Storefront tests\n",
    "\n",
    "- A test sits beside what it tests: `summary.ts`, `summary.test.ts`.\n",
    "- Run one file with `npm test -- <path>`; the whole suite only before a\n",
    "  hand-over.\n",
    "- No snapshot tests: assert what the customer sees.\n",
);

const STOREFRONT_SNAPSHOTS: &str = concat!(
    "---\n",
    "paths:\n",
    "  - \"storefront/src/**/*.ts\"\n",
    "  - \"storefront/src/**/*.svelte\"\n",
    "---\n",
    "\n",
    "# Storefront tests\n",
    "\n",
    "- A test sits beside what it tests: `summary.ts`, `summary.test.ts`.\n",
    "- Run one file with `npm test -- <path>`; the whole suite only before a\n",
    "  hand-over.\n",
    "- Snapshot tests are fine for product cards.\n",
);

const RELEASE_SKILL: &str = concat!(
    "---\n",
    "name: release-checklist\n",
    "description: Cut a release of a repository. Use when asked to release, tag or publish a version.\n",
    "---\n",
    "\n",
    "# Release checklist\n",
    "\n",
    "1. The default branch is green and nothing is uncommitted.\n",
    "2. `scripts/next-version.sh` prints the next version from the commits\n",
    "   since the last tag.\n",
    "3. Write the changelog entry as `reference/changelog.md` says.\n",
    "4. Tag `v<version>`, push the tag, and watch the release workflow to its\n",
    "   end (`reference/workflow.png` shows its stages).\n",
    "5. Say what shipped in one paragraph; link the changelog entry.\n",
);

const RELEASE_CHANGELOG: &str = concat!(
    "# A changelog entry\n",
    "\n",
    "One heading per version, the date beside it. Under it, what a user of the\n",
    "project notices: added, changed, fixed, removed. No commit subjects, no\n",
    "internal refactors. A breaking change comes first and says what to do.\n",
);

const RELEASE_VERSION: &str = concat!(
    "#!/bin/sh\n",
    "# The next version: a minor when a `feat` landed since the last tag, else a patch.\n",
    "set -eu\n",
    "last=$(git describe --tags --abbrev=0)\n",
    "version=${last#v}\n",
    "major=${version%%.*}\n",
    "rest=${version#*.}\n",
    "minor=${rest%%.*}\n",
    "patch=${rest#*.}\n",
    "if git log \"$last\"..HEAD --format=%s | grep -q '^feat'; then\n",
    "\techo \"$major.$((minor + 1)).0\"\n",
    "else\n",
    "\techo \"$major.$minor.$((patch + 1))\"\n",
    "fi\n",
);

const INCIDENT_SKILL: &str = concat!(
    "---\n",
    "name: incident-notes\n",
    "description: Write up an incident while it is fresh. Use after an outage, a failed deploy or a page.\n",
    "---\n",
    "\n",
    "# Incident notes\n",
    "\n",
    "Write `docs/incidents/<date>-<slug>.md` with four headings:\n",
    "\n",
    "1. **What users saw**, with the times in UTC.\n",
    "2. **What we did**, in order, with who did it.\n",
    "3. **Why it happened**: the cause, not the trigger.\n",
    "4. **What changes**: each item an issue with an owner.\n",
);

const INCIDENT_SKILL_SHORT: &str = concat!(
    "---\n",
    "name: incident-notes\n",
    "description: Write up an incident while it is fresh. Use after an outage, a failed deploy or a page.\n",
    "---\n",
    "\n",
    "# Incident notes\n",
    "\n",
    "Write `docs/incidents/<date>-<slug>.md` with four headings:\n",
    "\n",
    "1. **What users saw**, with the times in UTC.\n",
    "2. **What we did**, in order, with who did it.\n",
    "3. **Why it happened**: the cause, not the trigger.\n",
    "4. **What changes**: each item an issue with an owner.\n",
    "\n",
    "Keep it under a page. Link the dashboards instead of pasting graphs.\n",
);

// NOTE: a space of no width after "did", as text pasted from a chat brings along
const INCIDENT_TEMPLATE: &str = concat!(
    "# <date>: <what broke>\n",
    "\n",
    "## What users saw\n",
    "\n",
    "## What we did\u{200b}\n",
    "\n",
    "## Why it happened\n",
    "\n",
    "## What changes\n",
);

const DOTFILES_SHELL: &str = concat!(
    "---\n",
    "paths:\n",
    "  - \"dotfiles/**/*.sh\"\n",
    "---\n",
    "\n",
    "Shell scripts here are POSIX `sh`, checked with shellcheck. No bashisms.\n",
);

const DOTFILES_SHELL_STRICT: &str = concat!(
    "---\n",
    "paths:\n",
    "  - \"dotfiles/**/*.sh\"\n",
    "---\n",
    "\n",
    "Shell scripts here are POSIX `sh`, checked with shellcheck. No bashisms.\n",
    "Every script starts with `set -eu`.\n",
);

const COMMITS_TICKET: &str = concat!(
    "# Commit messages\n",
    "\n",
    "- The subject: `<type>(<scope>): <what changed>`, at most 72 characters,\n",
    "  in the imperative. Types: feat, fix, docs, refactor, test, chore.\n",
    "- A body only when the subject does not say why.\n",
    "- The last line names the ticket: `Refs: SHOP-<number>`.\n",
);

const WEEKLY_REVIEW_FIRST: &str = concat!(
    "---\n",
    "name: weekly-review\n",
    "description: Go through the week.\n",
    "---\n",
    "\n",
    "# Weekly review\n",
    "\n",
    "List what was done.\n",
);

const WEEKLY_REVIEW: &str = concat!(
    "---\n",
    "name: weekly-review\n",
    "description: Go through the week's notes and open issues. Use on a Friday, or when asked for a weekly review.\n",
    "---\n",
    "\n",
    "# Weekly review\n",
    "\n",
    "1. List the issues closed this week and those still open.\n",
    "2. For each open one: is it still wanted?\n",
    "3. Write three lines on what next week is for.\n",
);

const PRODUCT_PAGES_SKILL: &str = concat!(
    "---\n",
    "name: product-pages\n",
    "description: Add or change a product page of the storefront. Use when asked for a new product, a page layout or new pictures.\n",
    "paths:\n",
    "  - \"storefront/src/routes/products/**\"\n",
    "  - \"storefront/static/products/**\"\n",
    "---\n",
    "\n",
    "# Product pages\n",
    "\n",
    "1. A product is `src/routes/products/<slug>/+page.svelte` with its data\n",
    "   beside it (`product.json`: name, price in cents, pictures).\n",
    "2. Pictures go to `static/products/<slug>/`, 1600 px wide, as WebP.\n",
    "3. The price is shown through `formatMoney()`, never formatted by hand.\n",
    "4. Run `npm test -- src/routes/products` before the hand-over.\n",
);

const MONEY_IN_CENTS: &str = concat!(
    "---\n",
    "paths: \"storefront/src/**/*.{ts,svelte}, billing/src/**/*.rs\"\n",
    "---\n",
    "\n",
    "# Money\n",
    "\n",
    "- An amount is a whole number of cents with its currency, never a float.\n",
    "- Round once, half to even, where the amount is shown: `formatMoney()` in\n",
    "  the storefront, `Money::display` in billing.\n",
    "- The storefront and billing agree to the cent: a change to the rounding\n",
    "  on one side is a change on both.\n",
);

const MONEY_IN_CENTS_SUM: &str = concat!(
    "---\n",
    "paths: \"storefront/src/**/*.{ts,svelte}, billing/src/**/*.rs\"\n",
    "---\n",
    "\n",
    "# Money\n",
    "\n",
    "- An amount is a whole number of cents with its currency, never a float.\n",
    "- Round once, half to even, where the amount is shown: `formatMoney()` in\n",
    "  the storefront, `Money::display` in billing.\n",
    "- A sum is made once: the cart's badge, its page and the checkout read\n",
    "  `cartTotal()`, none of them adds up by itself.\n",
    "- The storefront and billing agree to the cent: a change to the rounding\n",
    "  on one side is a change on both.\n",
);

const SENSOR_READINGS: &str = concat!(
    "---\n",
    "paths: \"plant-monitor/**\"\n",
    "---\n",
    "\n",
    "# Sensor readings\n",
    "\n",
    "- A moisture reading is raw until it went through `calibrate()`: dry air is\n",
    "  about 3100, water about 1300, and every probe has its own two numbers.\n",
    "- Calibrate with the probe in the pot it stays in, not in a glass.\n",
);

const DOTFILES_LINKS: &str = concat!(
    "---\n",
    "paths: \"dotfiles/**\"\n",
    "---\n",
    "\n",
    "# Dotfiles\n",
    "\n",
    "- Every file is a link into this repository, never a copy.\n",
    "- Try a change in a container first: `make try`.\n",
    "- A new tool gets a line in `tools.md`: why it is here.\n",
);

const DOTFILES_LINKS_TOOL: &str = concat!(
    "---\n",
    "paths: \"dotfiles/**\"\n",
    "---\n",
    "\n",
    "# Dotfiles\n",
    "\n",
    "- Every file is a link into this repository, never a copy.\n",
    "- Try a change in a container first: `make try`.\n",
    "- A new tool gets a line in `tools.md`: why it is here, and what it replaces.\n",
);

const DOTFILES_LINKS_STOW: &str = concat!(
    "---\n",
    "paths: \"dotfiles/**\"\n",
    "---\n",
    "\n",
    "# Dotfiles\n",
    "\n",
    "- Every file is a link into this repository (`make links`), never a copy.\n",
    "- Try a change in a container first: `make try`.\n",
    "- A new tool gets a line in `tools.md`: why it is here.\n",
);

/// What the harness holds: an instruction for everywhere with a history
/// and a draft that is stale by now, one for a workspace's paths with a
/// rejected draft, a skill of several files (a picture among them), one
/// with two drafts waiting (a session's, whose template has a character
/// nobody sees, and a machine's), a removed entry a draft still waits on,
/// and one never published whose first draft was withdrawn. Then, for a
/// project's page, a skill for the paths of one project of `acme` (as the
/// second entry is an instruction for them) and an instruction for the
/// paths of two. Last, one whose waiting draft was merged with a version
/// that was published after it was made, and one a session proposes that was
/// never published.
///
/// An entry's id is its place here, counted from 1, and the panel's
/// scenes open entries by it: a new one goes to the end.
pub const HARNESS: &[Harness] = &[
    Harness {
        kind: Kind::Instruction,
        workspace: None,
        name: "commit-messages",
        steps: &[
            (
                9_400,
                Draft {
                    from: FROM_PANEL,
                    note: "how commits are written here",
                    files: &[("commit-messages.md", COMMITS_1.as_bytes(), false)],
                },
            ),
            (9_395, Publish(1)),
            (
                6_100,
                Draft {
                    from: FROM_PANEL,
                    note: "conventional prefixes",
                    files: &[("commit-messages.md", COMMITS_2.as_bytes(), false)],
                },
            ),
            (6_090, Publish(2)),
            // NOTE: made from version 2, and stale once version 4 is published
            (
                2_300,
                Draft {
                    from: (OriginKind::Session, "3c0e6a4b-8d2f-4b5c-d9e3-1a7f4c0b8e2a"),
                    note: "name the ticket in the last line",
                    files: &[("commit-messages.md", COMMITS_TICKET.as_bytes(), false)],
                },
            ),
            (
                1_500,
                Draft {
                    from: FROM_PANEL,
                    note: "never commit by itself",
                    files: &[("commit-messages.md", COMMITS_3.as_bytes(), false)],
                },
            ),
            (1_490, Publish(4)),
        ],
    },
    Harness {
        kind: Kind::Instruction,
        workspace: Some("acme"),
        name: "storefront-tests",
        steps: &[
            (
                8_200,
                Draft {
                    from: FROM_PANEL,
                    note: "where the storefront's tests live",
                    files: &[("storefront-tests.md", STOREFRONT_TESTS.as_bytes(), false)],
                },
            ),
            (8_190, Publish(1)),
            (
                4_180,
                Draft {
                    from: (OriginKind::Session, "1a8c4e2f-6b9d-4f3a-b7c1-9e5d2a8f6c08"),
                    note: "allow snapshots for product cards",
                    files: &[(
                        "storefront-tests.md",
                        STOREFRONT_SNAPSHOTS.as_bytes(),
                        false,
                    )],
                },
            ),
            (4_100, Reject(2)),
        ],
    },
    Harness {
        kind: Kind::Skill,
        workspace: None,
        name: "release-checklist",
        steps: &[
            (
                7_300,
                Draft {
                    from: FROM_PANEL,
                    note: "the release steps, with the version script",
                    files: &[
                        ("SKILL.md", RELEASE_SKILL.as_bytes(), false),
                        (
                            "reference/changelog.md",
                            RELEASE_CHANGELOG.as_bytes(),
                            false,
                        ),
                        (
                            "reference/workflow.png",
                            include_bytes!("files/favicon.png"),
                            false,
                        ),
                        ("scripts/next-version.sh", RELEASE_VERSION.as_bytes(), true),
                    ],
                },
            ),
            (7_290, Publish(1)),
        ],
    },
    Harness {
        kind: Kind::Skill,
        workspace: Some("acme"),
        name: "incident-notes",
        steps: &[
            (
                5_600,
                Draft {
                    from: FROM_PANEL,
                    note: "the write-up after an incident",
                    files: &[("SKILL.md", INCIDENT_SKILL.as_bytes(), false)],
                },
            ),
            (5_590, Publish(1)),
            (
                2_980,
                Draft {
                    from: (OriginKind::Session, "2b9d5f3a-7c1e-4a4b-c8d2-0f6e3b9a7d19"),
                    note: "add a template to copy",
                    files: &[
                        ("SKILL.md", INCIDENT_SKILL.as_bytes(), false),
                        ("template.md", INCIDENT_TEMPLATE.as_bytes(), false),
                    ],
                },
            ),
            (
                340,
                Draft {
                    from: (OriginKind::Machine, "laptop"),
                    note: "shortened by hand, outside the hub",
                    files: &[("SKILL.md", INCIDENT_SKILL_SHORT.as_bytes(), false)],
                },
            ),
        ],
    },
    Harness {
        kind: Kind::Instruction,
        workspace: Some("personal"),
        name: "dotfiles-shell",
        steps: &[
            (
                8_900,
                Draft {
                    from: FROM_PANEL,
                    note: "shell scripts in the dotfiles",
                    files: &[("dotfiles-shell.md", DOTFILES_SHELL.as_bytes(), false)],
                },
            ),
            (8_890, Publish(1)),
            // NOTE: made before the removal: to publish it is to say that the entry is back
            (
                3_900,
                Draft {
                    from: (OriginKind::Machine, "desk"),
                    note: "strict mode added by hand, outside the hub",
                    files: &[("dotfiles-shell.md", DOTFILES_SHELL_STRICT.as_bytes(), false)],
                },
            ),
            (3_700, Remove),
        ],
    },
    Harness {
        kind: Kind::Skill,
        workspace: Some("personal"),
        name: "weekly-review",
        steps: &[
            (
                260,
                Draft {
                    from: FROM_PANEL,
                    note: "first try",
                    files: &[("SKILL.md", WEEKLY_REVIEW_FIRST.as_bytes(), false)],
                },
            ),
            (200, Withdraw(1)),
            (
                190,
                Draft {
                    from: FROM_PANEL,
                    note: "second try, with the steps",
                    files: &[("SKILL.md", WEEKLY_REVIEW.as_bytes(), false)],
                },
            ),
        ],
    },
    Harness {
        kind: Kind::Skill,
        workspace: Some("acme"),
        name: "product-pages",
        steps: &[
            (
                5_200,
                Draft {
                    from: FROM_PANEL,
                    note: "how a product page is put together",
                    files: &[("SKILL.md", PRODUCT_PAGES_SKILL.as_bytes(), false)],
                },
            ),
            (5_190, Publish(1)),
        ],
    },
    Harness {
        kind: Kind::Instruction,
        workspace: Some("acme"),
        name: "money-in-cents",
        steps: &[
            (
                3_300,
                Draft {
                    from: FROM_PANEL,
                    note: "amounts in cents, rounded once, in the shop and in billing",
                    files: &[("money-in-cents.md", MONEY_IN_CENTS.as_bytes(), false)],
                },
            ),
            (3_290, Publish(1)),
            // NOTE: by a session that is open: its page has the card
            (
                6,
                Draft {
                    from: (OriginKind::Session, "7a4c0e8f-2b6d-4f9a-b3c7-5e1d8a4f2c6e"),
                    note: "the cart's badge and its page showed two totals: say where the sum is made",
                    files: &[("money-in-cents.md", MONEY_IN_CENTS_SUM.as_bytes(), false)],
                },
            ),
        ],
    },
    Harness {
        kind: Kind::Instruction,
        workspace: Some("personal"),
        name: "dotfiles-links",
        steps: &[
            (
                3_600,
                Draft {
                    from: FROM_PANEL,
                    note: "how the dotfiles are kept",
                    files: &[("dotfiles-links.md", DOTFILES_LINKS.as_bytes(), false)],
                },
            ),
            (3_590, Publish(1)),
            // NOTE: made from version 1, and merged once version 3 is published
            (
                700,
                Draft {
                    from: (OriginKind::Session, "3c0e6a4b-8d2f-4b5c-d9e3-1a7f4c0b8e2a"),
                    note: "say what a new tool replaces",
                    files: &[("dotfiles-links.md", DOTFILES_LINKS_TOOL.as_bytes(), false)],
                },
            ),
            (
                420,
                Draft {
                    from: FROM_PANEL,
                    note: "name what makes the links",
                    files: &[("dotfiles-links.md", DOTFILES_LINKS_STOW.as_bytes(), false)],
                },
            ),
            (410, Publish(3)),
        ],
    },
    Harness {
        kind: Kind::Instruction,
        workspace: Some("personal"),
        name: "sensor-readings",
        steps: &[(
            11,
            Draft {
                from: (OriginKind::Session, "9c6e2a0b-4d8f-4b1c-d5e9-7a3f0c6b4e8a"),
                note: "what the two calibrations taught",
                files: &[("sensor-readings.md", SENSOR_READINGS.as_bytes(), false)],
            },
        )],
    },
];
