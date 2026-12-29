//! Who did something: whoever makes, changes or decides anything in the
//! hub is a row of `actors`, and the thing refers to it (`created_by_id`,
//! `decided_by_id`). What a row says of itself is read through the view
//! `actors_named`.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    db::{Id, Metadata, record::insert},
    harness::{Origin, OriginKind},
    hub::machines::{self, MachineRecord},
    record,
    sessions::{self, SessionRecord},
    text_enum,
    tokens::TokenRecord,
};

/// What the hub's own token is called.
pub const HUBS_TOKEN: &str = "the hub's token";

text_enum! {
    /// What someone who does something is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ActorKind {
        Session = "session",
        /// Whoever uses the panel or the API.
        Panel = "panel",
        Machine = "machine",
        Import = "import",
        /// The hub itself.
        Hub = "ccdash",
    }
}

impl ActorKind {
    /// One of this kind as the harness tells of it on the wire: what it is
    /// called, and the id of its token.
    pub(crate) fn origin(self, name: Option<String>, token: Option<i64>) -> Origin {
        let (kind, unnamed) = match self {
            Self::Session => (OriginKind::Session, ""),
            Self::Panel => (OriginKind::Panel, HUBS_TOKEN),
            Self::Machine => (OriginKind::Machine, ""),
            Self::Import => (OriginKind::Import, ""),
            Self::Hub => (OriginKind::Builtin, ""),
        };
        Origin {
            kind,
            detail: Some(name.unwrap_or_else(|| unnamed.to_owned())),
            token,
        }
    }
}

record! {
    /// One who did something. It goes once nothing names it.
    #[derive(Debug, Clone)]
    pub struct ActorRecord in "actors" [id] {
        pub id: Id<ActorRecord>,
        pub kind: ActorKind,
        pub session_id: Option<Id<SessionRecord>>,
        /// The device or the key; none for the hub's own token, and where
        /// nobody noted which it was.
        pub token_id: Option<Id<TokenRecord>>,
        pub machine_id: Option<Id<MachineRecord>>,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// Whoever does something, for the write that notes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    /// A session, by the id Claude Code gave it.
    Session(String),
    /// Whoever uses the panel or the API: with the token of that id, or
    /// with the hub's own.
    Panel(Option<i64>),
    /// Someone at a shell of the machine, or what was found there.
    Machine(String),
    /// `ccdash import`.
    Import,
    /// The hub itself.
    Hub,
}

impl Actor {
    /// The session `session` of `host`, or without one whoever is at a
    /// shell there.
    pub fn on(host: &str, session: Option<&str>) -> Self {
        match session {
            Some(session) => Self::Session(session.to_owned()),
            None => Self::Machine(host.to_owned()),
        }
    }

    /// How a note names whoever wrote it: a session's id, or the word for
    /// who else it was; none for someone at a machine's shell. The column
    /// `signed` of `actors_named` says the same.
    pub fn signed(&self) -> Option<&str> {
        match self {
            Self::Session(uuid) => Some(uuid),
            Self::Panel(_) => Some(ActorKind::Panel.name()),
            Self::Machine(_) => None,
            Self::Import => Some(ActorKind::Import.name()),
            Self::Hub => Some(ActorKind::Hub.name()),
        }
    }

    /// The id of its row, which is made when it has none.
    ///
    /// # Errors
    ///
    /// The database's own.
    pub fn id(&self, conn: &Connection, now: i64) -> Result<Id<ActorRecord>> {
        let (mut session_id, mut token_id, mut machine_id) = (None, None, None);
        let kind = match self {
            Self::Session(uuid) => {
                session_id = Some(sessions::reserve(conn, uuid, now)?);
                ActorKind::Session
            }
            Self::Panel(token) => {
                // NOTE: one whose row went in the meantime is noted as the panel alone
                token_id = conn
                    .prepare_cached("SELECT id FROM tokens WHERE id = ?1")?
                    .query_row([token], |r| r.get(0))
                    .optional()?;
                ActorKind::Panel
            }
            Self::Machine(name) => {
                machine_id = Some(machines::reserve(conn, name, now)?);
                ActorKind::Machine
            }
            Self::Import => ActorKind::Import,
            Self::Hub => ActorKind::Hub,
        };
        let known = conn
            .prepare_cached(
                "SELECT id FROM actors WHERE kind = ?1 AND session_id IS ?2 AND token_id IS ?3
                    AND machine_id IS ?4",
            )?
            .query_row(params![kind, session_id, token_id, machine_id], |r| {
                r.get(0)
            })
            .optional()?;
        if let Some(id) = known {
            return Ok(id);
        }
        let actor = ActorRecord {
            id: Id::NEW,
            kind,
            session_id,
            token_id,
            machine_id,
            created_at: now,
            updated_at: now,
            metadata: Metadata::default(),
        };
        Ok(insert(conn, &actor)?)
    }
}

impl From<&Origin> for Actor {
    fn from(origin: &Origin) -> Self {
        let named = || origin.detail.clone().unwrap_or_default();
        match origin.kind {
            OriginKind::Panel => Self::Panel(origin.token),
            OriginKind::Session => Self::Session(named()),
            OriginKind::Machine => Self::Machine(named()),
            OriginKind::Builtin => Self::Hub,
            OriginKind::Import => Self::Import,
        }
    }
}

/// Deletes the rows that name someone nothing refers to any more, so that
/// what only they hold (a session's id, a device that is gone) can go too.
pub(crate) fn release(conn: &Connection) -> Result<()> {
    let named: Vec<String> = conn
        .prepare(
            "SELECT 'SELECT ' || f.\"from\" || ' FROM ' || m.name || ' WHERE ' || f.\"from\" || ' IS NOT NULL'
                FROM sqlite_master m, pragma_foreign_key_list(m.name) f
                WHERE m.type = 'table' AND f.\"table\" = 'actors' ORDER BY m.name, f.\"from\"",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    conn.execute(
        &format!(
            "DELETE FROM actors WHERE id NOT IN ({})",
            named.join(" UNION ")
        ),
        [],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
