//! [`Effective::get`], alone in its file. It is generic over what a
//! setting reads as, so it is compiled where it is called, in the hub: a
//! line added above it would have the hub compile every reader again, and
//! in this file nothing is added above it (`docs/development.md`, "Where a
//! change lands in a file").

use serde::de::DeserializeOwned;

use super::{Effective, Scope, definition};

impl Effective {
    /// The value of `key` in effect at `scope`: the most specific one set
    /// that reads as a `T`, else the default.
    ///
    /// # Panics
    ///
    /// When `key` is no setting or its default is no `T`: mistakes in the
    /// code, which the tests of the readers catch.
    pub fn get<T: DeserializeOwned>(&self, key: &str, scope: &Scope) -> T {
        let def = definition(key).unwrap_or_else(|| panic!("no setting {key}"));
        scope
            .chain()
            .into_iter()
            .filter(|at| def.scopes.contains(&at.kind))
            .find_map(|at| self.set.get(&(at.kind, at.id, def.key)))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_else(|| {
                serde_json::from_value(def.default.clone())
                    .unwrap_or_else(|e| panic!("the default of {key} is not what is read: {e}"))
            })
    }
}
