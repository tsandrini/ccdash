//! The API's TypeScript types for the panel, generated from the Rust
//! models with ts-rs into `web/src/lib/api/types.ts`, and beside them the
//! shared settings' definitions (`settings.json`) and the permissions'
//! catalogue (`permissions.json`). The tests fail while a committed file
//! is stale; `just types` rewrites all three.
//!
//! The types exist only with the `ts` feature (`ccdash_core::TS`), which
//! `just types` and the flake's test check turn on: without it
//! `types_ts_is_current` is listed and left out, so a plain `cargo test`
//! does not notice a stale `types.ts`.

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[cfg(feature = "ts")]
    use ts_rs::{Config, TS};

    /// The repository's root, where the panel's files are: two above this crate's.
    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    const FILE: &str = "web/src/lib/api/types.ts";

    #[cfg(feature = "ts")]
    fn generate(dir: &Path) {
        let cfg = Config::new().with_out_dir(dir).with_large_int("number");
        crate::model::Snapshot::export_all(&cfg).unwrap();
        crate::model::Update::export_all(&cfg).unwrap();
        crate::ask::Answer::export_all(&cfg).unwrap();
        crate::conversation::Conversation::export_all(&cfg).unwrap();
        crate::conversation::AgentRun::export_all(&cfg).unwrap();
        crate::conversation::Stats::export_all(&cfg).unwrap();
        crate::conversation::Prompt::export_all(&cfg).unwrap();
        crate::attachments::Attachment::export_all(&cfg).unwrap();
        crate::knowledge::Note::export_all(&cfg).unwrap();
        crate::knowledge::NoteView::export_all(&cfg).unwrap();
        crate::knowledge::Hit::export_all(&cfg).unwrap();
        crate::knowledge::Written::export_all(&cfg).unwrap();
        crate::knowledge::NoteOp::export_all(&cfg).unwrap();
        crate::model::Skill::export_all(&cfg).unwrap();
        crate::hub::http::PathListing::export_all(&cfg).unwrap();
        crate::worktrees::HostWorktrees::export_all(&cfg).unwrap();
        crate::worktrees::changes::Changes::export_all(&cfg).unwrap();
        crate::terminal::hub::HostShells::export_all(&cfg).unwrap();
        crate::store::Kept::export_all(&cfg).unwrap();
        crate::terminal::Control::export_all(&cfg).unwrap();
        crate::knowledge::Upsert::export_all(&cfg).unwrap();
        crate::knowledge::Query::export_all(&cfg).unwrap();
        crate::knowledge::projects::Projects::export_all(&cfg).unwrap();
        crate::knowledge::projects::Graph::export_all(&cfg).unwrap();
        crate::history::History::export_all(&cfg).unwrap();
        crate::analytics::Analytics::export_all(&cfg).unwrap();
        crate::analytics::LimitTracks::export_all(&cfg).unwrap();
        crate::push::Subscribe::export_all(&cfg).unwrap();
        crate::push::Subscription::export_all(&cfg).unwrap();
        crate::push::Outcome::export_all(&cfg).unwrap();
        crate::tokens::Token::export_all(&cfg).unwrap();
        crate::permissions::Denied::export_all(&cfg).unwrap();
        crate::permissions::Hint::export_all(&cfg).unwrap();
        crate::hub::http::Me::export_all(&cfg).unwrap();
        crate::hub::http::NewToken::export_all(&cfg).unwrap();
        crate::hub::http::Rename::export_all(&cfg).unwrap();
        crate::hub::http::SetProject::export_all(&cfg).unwrap();
        crate::hub::http::Reply::export_all(&cfg).unwrap();
        crate::hub::http::PutNote::export_all(&cfg).unwrap();
        crate::hub::http::Unsubscribe::export_all(&cfg).unwrap();
        crate::hub::http::TokenChange::export_all(&cfg).unwrap();
        crate::hub::http::Renew::export_all(&cfg).unwrap();
        crate::hub::http::LaunchBody::export_all(&cfg).unwrap();
        crate::hub::http::ExportBody::export_all(&cfg).unwrap();
        crate::list::Page::<crate::knowledge::Hit>::export_all(&cfg).unwrap();
        crate::hub::reports::ReportList::export_all(&cfg).unwrap();
        crate::hub::http::PrivateView::export_all(&cfg).unwrap();
        crate::hub::manage::NewProject::export_all(&cfg).unwrap();
        crate::hub::manage::MadeProject::export_all(&cfg).unwrap();
        crate::hub::manage::ProjectCheck::export_all(&cfg).unwrap();
        crate::hub::manage::RemovalView::export_all(&cfg).unwrap();
        crate::hub::manage::RemoveProject::export_all(&cfg).unwrap();
        crate::hub::manage::Removed::export_all(&cfg).unwrap();
        crate::hub::manage::RenameProject::export_all(&cfg).unwrap();
        crate::hub::manage::Renamed::export_all(&cfg).unwrap();
        crate::hub::manage::Directories::export_all(&cfg).unwrap();
        crate::hub::manage::RestoreProject::export_all(&cfg).unwrap();
        crate::hub::manage::Restored::export_all(&cfg).unwrap();
        ccdash_data::hub::workspaces::WorkspaceRow::export_all(&cfg).unwrap();
        crate::hub::workspaces::WorkspaceCard::export_all(&cfg).unwrap();
        crate::hub::workspaces::LookedAt::export_all(&cfg).unwrap();
        crate::hub::workspaces::NewWorkspace::export_all(&cfg).unwrap();
        crate::hub::workspaces::MadeWorkspace::export_all(&cfg).unwrap();
        crate::hub::workspaces::WorkspaceDetail::export_all(&cfg).unwrap();
        crate::hub::workspaces::RenameWorkspace::export_all(&cfg).unwrap();
        crate::hub::workspaces::MachineChoice::export_all(&cfg).unwrap();
        crate::hub::workspaces::WorkspaceCheck::export_all(&cfg).unwrap();
        crate::hub::workspaces::ConfirmWorkspace::export_all(&cfg).unwrap();
        crate::hub::workspaces::DeleteWorkspace::export_all(&cfg).unwrap();
        crate::hub::workspaces::DeletedWorkspace::export_all(&cfg).unwrap();
        crate::projects::ProjectOp::export_all(&cfg).unwrap();
        crate::hub::http::PrivateShow::export_all(&cfg).unwrap();
        crate::hub::http::Reveal::export_all(&cfg).unwrap();
        crate::model::LaunchTarget::export_all(&cfg).unwrap();
        crate::sync::SyncView::export_all(&cfg).unwrap();
        crate::sync::SyncStats::export_all(&cfg).unwrap();
        crate::hub::http::Resolve::export_all(&cfg).unwrap();
        crate::workspace::WorkspaceView::export_all(&cfg).unwrap();
        crate::workspace::HistoryEntry::export_all(&cfg).unwrap();
        crate::hub::http::WorkspaceConfigBody::export_all(&cfg).unwrap();
        crate::hub::http::WorkspaceUnitBody::export_all(&cfg).unwrap();
        crate::hub::http::WorkspaceHeldBody::export_all(&cfg).unwrap();
        crate::hub::http::WorkspaceConflictBody::export_all(&cfg).unwrap();
        crate::hub::http::WorkspaceResyncBody::export_all(&cfg).unwrap();
        crate::workspace::WorkspaceStats::export_all(&cfg).unwrap();
        crate::workspace::Coverage::export_all(&cfg).unwrap();
        crate::workspace::Preview::export_all(&cfg).unwrap();
        crate::hub::http::PushPrefs::export_all(&cfg).unwrap();
        crate::notify::Category::export_all(&cfg).unwrap();
        crate::catalog::PastPage::export_all(&cfg).unwrap();
        crate::catalog::PastDetail::export_all(&cfg).unwrap();
        crate::catalog::ConversationItem::export_all(&cfg).unwrap();
        crate::settings::Definition::export_all(&cfg).unwrap();
        crate::settings::Settings::export_all(&cfg).unwrap();
        crate::hub::http::SettingBody::export_all(&cfg).unwrap();
        crate::harness::View::export_all(&cfg).unwrap();
        crate::harness::Written::export_all(&cfg).unwrap();
        crate::hub::http::HarnessList::export_all(&cfg).unwrap();
        crate::hub::http::NewHarnessEntry::export_all(&cfg).unwrap();
        crate::hub::http::HarnessDraft::export_all(&cfg).unwrap();
        crate::hub::http::HarnessPublish::export_all(&cfg).unwrap();
        crate::hub::http::HarnessRestore::export_all(&cfg).unwrap();
        crate::hub::http::HarnessStale::export_all(&cfg).unwrap();
        crate::hub::http::HarnessRemoved::export_all(&cfg).unwrap();
        crate::harness::found::FoundView::export_all(&cfg).unwrap();
        crate::hub::http::HarnessFoundList::export_all(&cfg).unwrap();
        crate::hub::http::HarnessMachines::export_all(&cfg).unwrap();
        crate::hub::http::HarnessRemoval::export_all(&cfg).unwrap();
        crate::hub::http::HarnessReject::export_all(&cfg).unwrap();
        crate::hub::http::HarnessRemovedAll::export_all(&cfg).unwrap();
        crate::hub::http::HarnessImport::export_all(&cfg).unwrap();
        crate::hub::http::HarnessImported::export_all(&cfg).unwrap();
    }

    /// The shared settings' definitions, as the panel is built with them.
    const SETTINGS: &str = "web/src/lib/api/settings.json";

    #[test]
    fn settings_json_is_current() {
        let generated = crate::settings::definitions_json();
        let path = Path::new(ROOT).join(SETTINGS);
        if std::env::var_os("CCDASH_UPDATE_TYPES").is_some() {
            std::fs::write(&path, &generated).unwrap();
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == generated,
            "{SETTINGS} is stale: run `just types`"
        );
    }

    /// The permissions' catalogue, as the panel is built with it.
    const PERMISSIONS: &str = "web/src/lib/api/permissions.json";

    #[test]
    fn permissions_json_is_current() {
        let generated = crate::permissions::catalogue_json();
        let path = Path::new(ROOT).join(PERMISSIONS);
        if std::env::var_os("CCDASH_UPDATE_TYPES").is_some() {
            std::fs::write(&path, &generated).unwrap();
        }
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            committed == generated,
            "{PERMISSIONS} is stale: run `just types`"
        );
    }

    /// Without the `ts` feature no model has its type: the test keeps its
    /// name in the list and says where it runs.
    #[cfg(not(feature = "ts"))]
    #[test]
    #[ignore = "needs the `ts` feature: `just types` and `just verify` run it"]
    fn types_ts_is_current() {
        panic!("{FILE} is compared with the `ts` feature only: run `just types`");
    }

    #[cfg(feature = "ts")]
    #[test]
    fn types_ts_is_current() {
        let dir = std::env::temp_dir().join(format!("ccdash-types-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        generate(&dir);
        let generated = std::fs::read_to_string(dir.join("types.ts")).unwrap();
        let others: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n != "types.ts")
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            others.is_empty(),
            "types exported outside types.ts: {others:?}"
        );
        let path = Path::new(ROOT).join(FILE);
        if std::env::var_os("CCDASH_UPDATE_TYPES").is_some() {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &generated).unwrap();
        }
        // NOTE: a CRLF checkout (core.autocrlf) holds the same file
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(committed == generated, "{FILE} is stale: run `just types`");
    }
}
