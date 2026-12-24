//! What every list of the API shares: the parameters it takes, the
//! answer it gives and the SQL between them. A list is searched, filtered,
//! sorted and cut to a page here, on the hub, and says how many rows
//! match; `docs/development.md`, "Lists", has the rule and how to add one.
//!
//! A route describes what it sorts by in a [`Spec`], checks the request's
//! [`ListParams`] against it, puts its filters into a [`Where`] and reads
//! the [`Page`] with [`page`] (a list the hub holds in memory: [`slice`]).

mod sql;

use std::fmt;

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

pub use self::sql::{facet, page};
use crate::TS;

/// Rows of a page when the request does not say.
pub const LIMIT: usize = 100;
/// The most rows of one page.
pub const MAX_LIMIT: usize = 1000;
/// The longest search, in characters.
pub const MAX_Q: usize = 200;

/// Why a request's parameters are refused, in words: a 400. Nothing is
/// ever put right silently: a caller that asked for 5000 rows and gets
/// 1000 believes it has them all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// The parameters every list takes, as the query string has them.
// NOTE: text, not numbers: a refusal then names the parameter, and serde_urlencoded reads
// no number in a flattened struct
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListParams {
    pub limit: Option<String>,
    pub offset: Option<String>,
    pub q: Option<String>,
    pub order_by: Option<String>,
    pub order_dir: Option<String>,
}

/// Which way a list is sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Asc,
    Desc,
}

/// One name `order_by` takes.
#[derive(Debug, PartialEq, Eq)]
pub struct Order {
    pub name: &'static str,
    /// What it sorts by in SQL, with bound parameters at most; empty for a
    /// list sorted in memory, which goes by `name`.
    pub sql: &'static str,
    /// The direction without an `order_dir`.
    pub dir: Dir,
}

impl Order {
    /// A name sorted from the first letter on.
    pub const fn asc(name: &'static str, sql: &'static str) -> Self {
        Self {
            name,
            sql,
            dir: Dir::Asc,
        }
    }

    /// A time or an amount: the newest or the largest first.
    pub const fn desc(name: &'static str, sql: &'static str) -> Self {
        Self {
            name,
            sql,
            dir: Dir::Desc,
        }
    }
}

/// What a list can be asked.
#[derive(Debug)]
pub struct Spec {
    /// What it sorts by; the first is the default.
    pub orders: &'static [Order],
    /// The order by how well a row matches, for a list that ranks: the
    /// default with a search, and the same as the first order without one.
    pub best: Option<&'static Order>,
    /// The rows' unique id in SQL: the last sort key, so that no page
    /// repeats or skips a row.
    pub id: &'static str,
    /// Whether it can be searched (`q`).
    pub search: bool,
    /// Whether `order_dir` may turn it round.
    pub turns: bool,
}

/// A request's parameters, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub limit: usize,
    pub offset: usize,
    /// The search, trimmed; None when there is nothing to search for.
    pub q: Option<String>,
    pub order: &'static Order,
    pub dir: Dir,
}

/// `text` as a whole number, or the refusal that names `what`.
fn number(what: &str, text: &str) -> Result<usize, Refused> {
    text.parse()
        .map_err(|_| Refused(format!("{what} is a whole number, not {text:?}")))
}

impl ListParams {
    /// The parameters as `spec` takes them.
    ///
    /// # Errors
    ///
    /// [`Refused`] for a `limit` outside 1 to [`MAX_LIMIT`], an `offset`
    /// that is no number, a search too long or on a list without one, and
    /// an `order_by` or `order_dir` the list does not have.
    pub fn check(&self, spec: &'static Spec) -> Result<List, Refused> {
        let given = |text: &Option<String>| text.clone().filter(|t| !t.is_empty());
        let limit = match given(&self.limit) {
            None => LIMIT,
            Some(text) => number("limit", &text)?,
        };
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(Refused(format!(
                "limit is 1 to {MAX_LIMIT}, not {limit}: ask for the next page with offset"
            )));
        }
        let offset = match given(&self.offset) {
            None => 0,
            Some(text) => number("offset", &text)?,
        };
        // NOTE: SQLite counts in i64
        if i64::try_from(offset).is_err() {
            return Err(Refused(format!("offset {offset} is past every list")));
        }
        let q = given(&self.q)
            .map(|q| q.trim().to_owned())
            .filter(|q| !q.is_empty());
        if let Some(q) = &q {
            if !spec.search {
                return Err(Refused("this list has no search (q)".into()));
            }
            let length = q.chars().count();
            if length > MAX_Q {
                return Err(Refused(format!(
                    "q is at most {MAX_Q} characters, not {length}"
                )));
            }
        }
        let first = &spec.orders[0];
        let best = spec.best.filter(|_| q.is_some());
        let order = match given(&self.order_by) {
            None => best.unwrap_or(first),
            Some(name) => {
                if spec.best.is_some_and(|b| b.name == name) {
                    best.unwrap_or(first)
                } else {
                    spec.orders
                        .iter()
                        .find(|o| o.name == name)
                        .ok_or_else(|| spec.unknown(&name))?
                }
            }
        };
        let dir = match given(&self.order_dir).as_deref() {
            None => order.dir,
            Some("asc") => Dir::Asc,
            Some("desc") => Dir::Desc,
            Some(other) => {
                return Err(Refused(format!("order_dir is asc or desc, not {other:?}")));
            }
        };
        if !spec.turns && dir != order.dir {
            return Err(Refused("this list has one direction only".into()));
        }
        Ok(List {
            limit,
            offset,
            q,
            order,
            dir,
        })
    }
}

impl Spec {
    /// The refusal of an `order_by` it does not have.
    fn unknown(&self, name: &str) -> Refused {
        let names: Vec<&str> = self
            .best
            .into_iter()
            .chain(self.orders)
            .map(|o| o.name)
            .collect();
        Refused(format!("order_by is {}, not {name:?}", names.join(", ")))
    }
}

impl List {
    /// The `ORDER BY` of the page: rows without a value last in either
    /// direction, then by the unique id.
    pub fn order_sql(&self, spec: &Spec) -> String {
        let (by, id) = (self.order.sql, spec.id);
        let dir = match self.dir {
            Dir::Asc => "ASC",
            Dir::Desc => "DESC",
        };
        format!("{by} {dir} NULLS LAST, {id} {dir}")
    }

    /// `ascending` as the request wants it: for a list sorted in memory.
    pub fn turn(&self, ascending: std::cmp::Ordering) -> std::cmp::Ordering {
        match self.dir {
            Dir::Asc => ascending,
            Dir::Desc => ascending.reverse(),
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl ListParams {
    /// The parameters `pairs` names, for a test.
    ///
    /// # Panics
    ///
    /// For a name no list takes.
    pub fn of(pairs: &[(&str, &str)]) -> Self {
        let mut out = Self::default();
        for (name, value) in pairs {
            let field = match *name {
                "limit" => &mut out.limit,
                "offset" => &mut out.offset,
                "q" => &mut out.q,
                "order_by" => &mut out.order_by,
                "order_dir" => &mut out.order_dir,
                other => panic!("no parameter {other}"),
            };
            *field = Some((*value).to_owned());
        }
        out
    }
}

#[cfg(any(test, feature = "testing"))]
impl List {
    /// What `spec` makes of `pairs`, for a test.
    ///
    /// # Panics
    ///
    /// When it refuses them.
    pub fn asked(spec: &'static Spec, pairs: &[(&str, &str)]) -> Self {
        ListParams::of(pairs).check(spec).unwrap()
    }
}

/// A page of a list. An `offset` past the end has no items and the true
/// `total`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Rows that match, over every page.
    pub total: usize,
    pub limit: usize,
    pub offset: usize,
}

impl<T> Page<T> {
    /// The same page of what `f` makes of each row.
    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            total: self.total,
            limit: self.limit,
            offset: self.offset,
        }
    }
}

/// The page of `rows`, every row that matches, sorted already.
pub fn slice<T>(rows: impl ExactSizeIterator<Item = T>, list: &List) -> Page<T> {
    Page {
        total: rows.len(),
        items: rows.skip(list.offset).take(list.limit).collect(),
        limit: list.limit,
        offset: list.offset,
    }
}

/// One value a filter can take and how many rows it would leave, under
/// every other filter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "FilterChoice")]
pub struct Choice {
    pub value: String,
    pub count: usize,
}

/// The rows a list covers: conditions joined with AND, each named after
/// the filter it comes from, so that a filter's own choices are counted
/// without it ([`facet`]).
#[derive(Debug, Default)]
pub struct Where {
    conditions: Vec<(&'static str, String)>,
    values: Vec<(&'static str, Value)>,
}

impl Where {
    /// Adds a condition that comes from no filter the list counts choices
    /// of: the sight, the search.
    pub fn always(self, sql: impl Into<String>) -> Self {
        self.when("", sql)
    }

    /// Adds the condition of `filter`.
    pub fn when(mut self, filter: &'static str, sql: impl Into<String>) -> Self {
        self.conditions.push((filter, sql.into()));
        self
    }

    /// Gives the parameter `name` (`:name`) its value, for the conditions
    /// and for the list's columns and orders alike.
    pub fn bind(mut self, name: &'static str, value: impl Into<Value>) -> Self {
        self.values.push((name, value.into()));
        self
    }

    /// `column` is one of `values`; nothing chosen is any.
    pub fn one_of(
        self,
        filter: &'static str,
        column: &str,
        name: &'static str,
        values: &[impl AsRef<str>],
    ) -> Self {
        if values.is_empty() {
            return self;
        }
        let list: Vec<&str> = values.iter().map(AsRef::as_ref).collect();
        self.when(
            filter,
            format!("{column} IN (SELECT value FROM json_each({name}))"),
        )
        .bind(name, serde_json::json!(list).to_string())
    }

    /// The condition, without that of the filter `without`.
    fn sql(&self, without: Option<&str>) -> String {
        let kept: Vec<String> = self
            .conditions
            .iter()
            .filter(|(filter, _)| Some(*filter) != without)
            .map(|(_, sql)| format!("({sql})"))
            .collect();
        if kept.is_empty() {
            "TRUE".to_owned()
        } else {
            kept.join(" AND ")
        }
    }
}

/// `list` as the values between its commas, without the empty ones.
pub fn values(list: Option<&str>) -> Vec<String> {
    list.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The words of a search as `LIKE` patterns (`ESCAPE '\'`), each found
/// anywhere in the text: a row matches when it holds all of them.
pub fn like_words(q: &str) -> Vec<String> {
    q.split_whitespace()
        .map(|word| {
            let mut pattern = String::with_capacity(word.len() + 2);
            pattern.push('%');
            for c in word.chars() {
                if matches!(c, '%' | '_' | '\\') {
                    pattern.push('\\');
                }
                pattern.push(c);
            }
            pattern.push('%');
            pattern
        })
        .collect()
}

/// The words of `text` as the full-text index has them (`unicode61`): one
/// of signs only is none, as the index has nothing for it, and an accent
/// written as a character of its own stays in its word.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let accent = |c: char| ('\u{300}'..='\u{36f}').contains(&c);
    text.split(move |c: char| !(c.is_alphanumeric() || c == '_' || accent(c)))
        .filter(|word| word.contains(char::is_alphanumeric))
}

/// A search as an FTS5 query: a row matches when it holds every word, as
/// a word or the start of one. None when it has no word to look for.
pub fn fts_words(q: &str) -> Option<String> {
    let terms: Vec<String> = words(q).map(|word| format!("\"{word}\"*")).collect();
    (!terms.is_empty()).then(|| terms.join(" AND "))
}

#[cfg(test)]
mod tests;
