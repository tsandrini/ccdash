//! Reading one frame of the link as a message ([`decode`]).
//!
//! serde reads an enum that names its variant in a field (`type`) by
//! keeping every value of the frame first, in a form of its own, whatever
//! the variant's types take: a frame of many small values costs several
//! times its size before a bound of a list is asked. So a frame's type is
//! found first with nothing built of the frame, and a type that bounds
//! what it carries is read straight from the text ([`Wire::bounded`]).
//! Where the type is the frame's first key, as serde writes it, nothing
//! after it is looked at for that ([`first_type`]); any other frame is
//! looked over whole. A frame that does not read is looked over whole for
//! what names it ([`Unknown`]).

use std::fmt;

use serde::de::{DeserializeOwned, DeserializeSeed, Deserializer, IgnoredAny, MapAccess};
use serde::de::{SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

use super::{ECHO_MAX, Frame, Unknown};

/// The most values of one frame that [`Unknown::echo`] keeps.
pub const ECHO_VALUES: usize = 64;

/// The messages of one direction of the link, as [`decode`] reads them.
pub trait Wire: DeserializeOwned {
    /// Reads the frame `text` of the type `kind` straight from its text,
    /// for a type that bounds the lists it carries: nothing past a bound
    /// is built. None for every other type, which is read as the enum.
    fn bounded(kind: &str, text: &str) -> Option<serde_json::Result<Self>> {
        let _ = (kind, text);
        None
    }
}

/// The top of a frame: its `type` where that is a string, and its short
/// values.
#[derive(Default)]
struct Top {
    kind: Option<String>,
    echo: Map<String, Value>,
}

/// Reads the [`Top`] of a frame and passes over the rest of it: with its
/// short values (`echo`), or for its type alone.
struct Shallow {
    echo: bool,
}

impl<'de> DeserializeSeed<'de> for Shallow {
    type Value = Top;

    fn deserialize<D: Deserializer<'de>>(self, reader: D) -> Result<Top, D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Shallow {
    type Value = Top;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a frame")
    }

    fn visit_bool<E>(self, _: bool) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_str<E>(self, _: &str) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_unit<E>(self) -> Result<Top, E> {
        Ok(Top::default())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Top, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Top::default())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Top, A::Error> {
        let mut top = Top::default();
        while let Some(key) = map.next_key::<String>()? {
            let named = key == "type";
            let most = if named { usize::MAX } else { ECHO_MAX };
            let mut short = map.next_value_seed(Short { most })?;
            if named {
                top.kind = match short.take_if(|value| value.is_string()) {
                    Some(Value::String(kind)) => Some(kind),
                    _ => None,
                };
            }
            let room = top.echo.len() < ECHO_VALUES || top.echo.contains_key(&key);
            if let Some(value) = short.filter(|_| self.echo && room) {
                top.echo.insert(key, value);
            }
        }
        Ok(top)
    }
}

/// Reads one value of a frame's top: a boolean, a number, or a string of
/// at most `most` bytes. A longer string and a null are none, and neither
/// is a list or an object, which is passed over with nothing built of it.
struct Short {
    most: usize,
}

impl<'de> DeserializeSeed<'de> for Short {
    type Value = Option<Value>;

    fn deserialize<D: Deserializer<'de>>(self, reader: D) -> Result<Option<Value>, D::Error> {
        reader.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Short {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Option<Value>, E> {
        Ok(Some(Value::Bool(value)))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Option<Value>, E> {
        Ok(Some(Value::from(value)))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Option<Value>, E> {
        Ok(Some(Value::from(value)))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Option<Value>, E> {
        Ok(Number::from_f64(value).map(Value::Number))
    }

    fn visit_str<E>(self, value: &str) -> Result<Option<Value>, E> {
        Ok((value.len() <= self.most).then(|| Value::String(value.to_owned())))
    }

    fn visit_unit<E>(self) -> Result<Option<Value>, E> {
        Ok(None)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Option<Value>, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(None)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Option<Value>, A::Error> {
        while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(None)
    }
}

/// The top of the frame `text`, with its short values where `echo` asks
/// for them.
///
/// # Errors
///
/// What is no JSON.
fn top(text: &str, echo: bool) -> serde_json::Result<Top> {
    let mut reader = serde_json::Deserializer::from_str(text);
    let top = Shallow { echo }.deserialize(&mut reader)?;
    reader.end()?;
    Ok(top)
}

/// The JSON string that `text` begins with, white space before it passed
/// over, and what comes after it.
fn leading_string(text: &str) -> Option<(String, &str)> {
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<String>();
    let value = values.next()?.ok()?;
    Some((value, &text[values.byte_offset()..]))
}

/// The type of the frame `text` where `type` is its first key and names
/// a string, as serde writes every message, with how many bytes of the
/// frame it took to know: nothing after them is looked at. None for any
/// other frame, whatever it is.
fn first_type(text: &str) -> Option<(String, usize)> {
    // NOTE: what JSON calls white space, no more: the read that follows takes no other
    const SPACE: [char; 4] = [' ', '\t', '\n', '\r'];
    let rest = text.trim_start_matches(SPACE).strip_prefix('{')?;
    let (key, rest) = leading_string(rest)?;
    let rest = rest.trim_start_matches(SPACE).strip_prefix(':')?;
    let (kind, rest) = leading_string(rest)?;
    (key == "type").then(|| (kind, text.len() - rest.len()))
}

/// What [`Unknown::echo`] keeps of the frame `text`: its top-level
/// numbers, booleans and strings up to [`ECHO_MAX`] bytes, without its
/// `type`, the first [`ECHO_VALUES`] of them. Empty for what is no object.
pub fn echo_in(text: &str) -> Map<String, Value> {
    top(text, true).map(|top| top.echo).unwrap_or_default()
}

/// Reads one text frame as a `T` (`ToHub` on the hub, `ToCollector` on a
/// collector). Unknown fields are ignored at every depth; whatever else
/// does not read comes back as [`Frame::Unknown`] instead of an error: of
/// the frame's type where that could be told (its first key, or the
/// frame is JSON), with why, which for what is no JSON says so.
pub fn decode<T: Wire>(text: &str) -> Frame<T> {
    let unknown = |kind: Option<String>, echo, why| {
        let kind = kind.unwrap_or_else(|| "?".into());
        Frame::Unknown(Unknown { kind, echo, why })
    };
    let kind = match first_type(text) {
        Some((kind, _)) => Some(kind),
        None => match top(text, false) {
            Ok(top) => top.kind,
            Err(e) => return unknown(None, Map::new(), format!("not JSON: {e}")),
        },
    };
    let bounded = kind.as_deref().and_then(|kind| T::bounded(kind, text));
    let said = match bounded.unwrap_or_else(|| serde_json::from_str(text)) {
        Ok(msg) => return Frame::Known(msg),
        // NOTE: the type was the first key and the rest was not looked at until this read
        Err(e) if !e.is_data() => return unknown(kind, Map::new(), format!("not JSON: {e}")),
        Err(e) => e.to_string(),
    };
    // NOTE: without its position, so that the complaint is the same for every frame of the
    // kind and is logged once, and without serde's list of every name it does know
    let said = said
        .rsplit_once(" at line ")
        .map_or(&*said, |(said, _)| said);
    let why = said.split(", expected one of").next().unwrap_or(said);
    unknown(kind, echo_in(text), why.to_owned())
}

#[cfg(test)]
mod tests;
