//! What a column holds, as a type: an id of one table, JSON, a word out
//! of a fixed set.

use std::{
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::{Deref, DerefMut},
};

use rusqlite::{
    ToSql,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, Value, ValueRef},
};
use serde::{Serialize, de::DeserializeOwned};

use super::Record;

/// A type a record's field may have, and the column it wants.
pub trait Field: ToSql + FromSql {
    /// The column's declared type.
    const KIND: &'static str;
    /// Whether the column may be empty.
    const NULLABLE: bool = false;
    /// The table whose id it is.
    const TABLE: Option<&'static str> = None;
    /// The words it is one of ([`text_enum!`](crate::text_enum)); none when
    /// it is no such.
    const WORDS: &'static [&'static str] = &[];
}

macro_rules! fields {
    ($($type:ty => $kind:literal),+ $(,)?) => {
        $(impl Field for $type {
            const KIND: &'static str = $kind;
        })+
    };
}

fields! {
    i64 => "INTEGER",
    i32 => "INTEGER",
    u32 => "INTEGER",
    bool => "INTEGER",
    f64 => "REAL",
    String => "TEXT",
    Vec<u8> => "BLOB",
}

impl<F: Field> Field for Option<F> {
    const KIND: &'static str = F::KIND;
    const NULLABLE: bool = true;
    const TABLE: Option<&'static str> = F::TABLE;
    const WORDS: &'static [&'static str] = F::WORDS;
}

/// The integer id of a row of the table `T` is a row of. An id of another
/// table does not stand in for it: the compiler refuses.
pub struct Id<T>(i64, PhantomData<fn() -> T>);

impl<T> Id<T> {
    /// A row that is not stored yet: SQLite gives it its id.
    pub const NEW: Self = Self(0, PhantomData);

    pub fn new(id: i64) -> Self {
        Self(id, PhantomData)
    }

    pub fn get(self) -> i64 {
        self.0
    }
}

// NOTE: by hand, since a derive would ask the same of `T`
impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Id<T> {}

impl<T> PartialEq for Id<T> {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl<T> Eq for Id<T> {}

impl<T> PartialOrd for Id<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for Id<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }
}

impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.hash(state);
    }
}

impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

impl<T> fmt::Display for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl<T> ToSql for Id<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::Owned(match self.0 {
            0 => Value::Null,
            id => Value::Integer(id),
        }))
    }
}

impl<T> FromSql for Id<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        i64::column_result(value).map(Self::new)
    }
}

impl<T: Record> Field for Id<T> {
    const KIND: &'static str = "INTEGER";
    const TABLE: Option<&'static str> = Some(T::TABLE);
}

/// A value kept as JSON in a text column. Reads as the value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Json<T>(pub T);

impl<T> Deref for Json<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Json<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

impl<T: Serialize> ToSql for Json<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        serde_json::to_string(&self.0)
            .map(|text| ToSqlOutput::Owned(Value::Text(text)))
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
    }
}

impl<T: DeserializeOwned> FromSql for Json<T> {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        serde_json::from_str(value.as_str()?)
            .map(Self)
            .map_err(FromSqlError::other)
    }
}

impl<T: Serialize + DeserializeOwned> Field for Json<T> {
    const KIND: &'static str = "TEXT";
}

/// The `metadata` every table of things has: facts that have no column of
/// their own yet, by name.
pub type Metadata = Json<serde_json::Map<String, serde_json::Value>>;

/// A column holds a word its [`text_enum!`](crate::text_enum) has not.
#[derive(Debug)]
pub struct NotInEnum {
    pub of: &'static str,
    pub word: String,
}

impl fmt::Display for NotInEnum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is no {}", self.word, self.of)
    }
}

impl std::error::Error for NotInEnum {}

/// An enum kept as a word in a text column.
///
/// Gives it `name()`, `parse()`, `ALL`, and a column's reading and writing;
/// a word it has not is an error on reading. The words are what is stored: a variant
/// may be renamed, its word needs a migration.
///
/// ```ignore
/// text_enum! {
///     /// How a request stands.
///     #[derive(Debug, Clone, Copy, PartialEq, Eq)]
///     pub enum State {
///         Pending = "pending",
///         /// The owner said yes.
///         Approved = "approved",
///     }
/// }
/// ```
#[macro_export]
macro_rules! text_enum {
    ($(#[$meta:meta])* $vis:vis enum $name:ident {
        $($(#[$of:meta])* $variant:ident = $word:literal),+ $(,)?
    }) => {
        $(#[$meta])*
        $vis enum $name {
            $($(#[$of])* $variant),+
        }

        #[allow(dead_code, reason = "an enum of its own need not use all of them")]
        impl $name {
            /// Every one of them.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The word it is stored as.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }

            /// The one stored as `word`.
            pub fn parse(word: &str) -> Option<Self> {
                match word {
                    $($word => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }

        impl $crate::db::values_of::ToSql for $name {
            fn to_sql(&self) -> $crate::db::values_of::Result<$crate::db::values_of::ToSqlOutput<'_>> {
                Ok(self.name().into())
            }
        }

        impl $crate::db::values_of::FromSql for $name {
            fn column_result(
                value: $crate::db::values_of::ValueRef<'_>,
            ) -> $crate::db::values_of::FromSqlResult<Self> {
                let word = value.as_str()?;
                Self::parse(word)
                    .ok_or_else(|| {
                        $crate::db::values_of::FromSqlError::other($crate::db::NotInEnum {
                            of: stringify!($name),
                            word: word.to_owned(),
                        })
                    })
            }
        }

        impl $crate::db::Field for $name {
            const KIND: &'static str = "TEXT";
            const WORDS: &'static [&'static str] = &[$($word),+];
        }
    };
}

/// What [`text_enum!`](crate::text_enum) names of `rusqlite`, so that a
/// crate using it need not import it.
#[doc(hidden)]
pub mod of {
    pub use rusqlite::{
        Result, ToSql,
        types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
    };
}

#[cfg(test)]
mod tests;
