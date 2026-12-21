use serde_json::json;

use super::*;
use crate::{
    harness::{Found, FoundFile, MAX_FILES, MAX_FOUND_FILES, MAX_FOUND_ITEMS, check_found_sizes},
    protocol::{ToCollector, ToHub},
};

/// Counts what a test's thread holds of the heap, so that a bound of the
/// decoder is asserted by what was allocated and not by the size of the
/// process.
mod counted {
    use std::{
        alloc::{GlobalAlloc, Layout, System},
        cell::Cell,
    };

    thread_local! {
        static NOW: Cell<usize> = const { Cell::new(0) };
        static PEAK: Cell<usize> = const { Cell::new(0) };
    }

    fn count(more: usize, less: usize) {
        // NOTE: cells without a destructor: there while the thread ends too
        let _ = NOW.try_with(|now| {
            now.set((now.get() + more).saturating_sub(less));
            let _ = PEAK.try_with(|peak| peak.set(peak.get().max(now.get())));
        });
    }

    struct Counting;

    // SAFETY: every call goes on to the system's allocator as it came
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count(layout.size(), 0);
            // SAFETY: the caller's contract, handed on
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            count(0, layout.size());
            // SAFETY: the caller's contract, handed on
            unsafe { System.dealloc(ptr, layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
            count(size, layout.size());
            // SAFETY: the caller's contract, handed on
            unsafe { System.realloc(ptr, layout, size) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    /// What `run` gives, and the most bytes its thread held at once while
    /// it ran, over what it held before.
    pub fn peak<T>(run: impl FnOnce() -> T) -> (T, usize) {
        let before = NOW.with(Cell::get);
        PEAK.with(|peak| peak.set(before));
        let out = run();
        (out, PEAK.with(Cell::get) - before)
    }
}

/// A part of a report with `items` written out, its type first or last.
fn part(items: &str, type_first: bool) -> String {
    let (first, last) = match type_first {
        true => (r#""type":"harness_found","#, ""),
        false => ("", r#","type":"harness_found""#),
    };
    format!(r#"{{{first}"walk":33,"part":0,"last":false,"items":[{items}]{last}}}"#)
}

fn unknown<T: Wire>(frame: Frame<T>) -> Unknown {
    match frame {
        Frame::Unknown(unknown) => unknown,
        Frame::Known(_) => panic!("read"),
    }
}

#[test]
fn a_part_of_more_items_than_a_report_has_is_left_out_with_nothing_built_past_the_bound() {
    let one = r#"{"place":{},"kind":"rule","path":""}"#;
    let items = |count: usize| vec![one; count].join(",");
    // as many as a report has: read
    let text = part(&items(MAX_FOUND_ITEMS), true);
    let Frame::Known(ToHub::HarnessFound(read)) = decode::<ToHub>(&text) else {
        panic!("not read")
    };
    assert_eq!(read.items.len(), MAX_FOUND_ITEMS);
    // 50 000 of them, 2 MiB: left out at the one past the bound, wherever the type is written
    let most = 2 * MAX_FOUND_ITEMS * size_of::<Found>() + 4096;
    for type_first in [true, false] {
        let text = part(&items(50_000), type_first);
        let (frame, held) = counted::peak(|| decode::<ToHub>(&text));
        let unknown = unknown(frame);
        assert_eq!(unknown.kind, "harness_found");
        assert_eq!(
            unknown.why,
            "invalid length 401, expected at most 400 items"
        );
        assert_eq!(
            Value::Object(unknown.echo),
            json!({"walk": 33, "part": 0, "last": false})
        );
        assert!(
            held <= most,
            "{held} bytes held of a frame of {}",
            text.len()
        );
    }
}

#[test]
fn an_item_of_far_more_files_than_a_version_has_ends_the_reading_of_its_part() {
    let file = r#"{"path":"a","content":""}"#;
    let item = |count: usize| {
        let files = vec![file; count].join(",");
        format!(r#"{{"place":{{}},"kind":"skill","path":"skills/s","files":[{files}]}}"#)
    };
    // a little over what a version holds: read, and refused by name
    let text = part(&item(MAX_FOUND_FILES), true);
    let Frame::Known(ToHub::HarnessFound(read)) = decode::<ToHub>(&text) else {
        panic!("not read")
    };
    assert_eq!(read.items[0].files.len(), MAX_FOUND_FILES);
    let sizes = read.items[0].files.iter().map(|file| (&*file.path, 0));
    let why = check_found_sizes(sizes).unwrap_err();
    let said = format!("{MAX_FOUND_FILES} files: a version has at most {MAX_FILES}");
    assert_eq!(why, said);
    // 50 000 of them, 1 MiB: the part is left out at the file past the bound
    let most = 2 * MAX_FOUND_FILES * (size_of::<FoundFile>() + 8) + 4096;
    let text = part(&item(50_000), true);
    let (frame, held) = counted::peak(|| decode::<ToHub>(&text));
    let unknown = unknown(frame);
    assert_eq!(unknown.kind, "harness_found");
    assert_eq!(
        unknown.why,
        "invalid length 129, expected at most 128 files"
    );
    assert!(
        held <= most,
        "{held} bytes held of a frame of {}",
        text.len()
    );
}

#[test]
fn what_names_a_frame_that_does_not_read_is_found_with_nothing_built_of_the_rest() {
    // a type of the future with 50 000 objects in it: its echo costs what the echo holds
    let deep = vec![r#"{"a":[1,2]}"#; 50_000].join(",");
    let text = format!(r#"{{"type":"from_the_future","id":"w-1","deep":[{deep}],"n":3}}"#);
    let (echo, held) = counted::peak(|| echo_in(&text));
    assert_eq!(Value::Object(echo), json!({"id": "w-1", "n": 3}));
    assert!(
        held <= 4096,
        "{held} bytes held of a frame of {}",
        text.len()
    );
    // more short values than an echo keeps: the first ones
    let many: Vec<String> = (0..10_000).map(|n| format!(r#""k{n:05}":{n}"#)).collect();
    let text = format!(r#"{{"type":"from_the_future",{}}}"#, many.join(","));
    let unknown = unknown(decode::<ToCollector>(&text));
    assert_eq!(unknown.kind, "from_the_future");
    assert_eq!(unknown.echo.len(), ECHO_VALUES);
    assert_eq!(unknown.echo["k00063"], json!(63));
    // a `type` that is no string names nothing, and is one of the values
    let unknown = self::unknown(decode::<ToHub>(r#"{"type":7,"id":1}"#));
    assert_eq!(unknown.kind, "?");
    assert_eq!(Value::Object(unknown.echo), json!({"type": 7, "id": 1}));
    // what is no JSON says where
    let unknown = self::unknown(decode::<ToHub>(r#"{"id":1,"type":"hello""#));
    assert_eq!((unknown.kind.as_str(), unknown.echo.len()), ("?", 0));
    assert!(unknown.why.starts_with("not JSON: "), "{}", unknown.why);
}

#[test]
fn a_frame_that_opens_with_its_type_is_known_by_it_with_nothing_more_looked_at() {
    // as serde writes a message: the type is known from the frame's first bytes
    let opens = r#"{"type":"harness_found""#;
    let items = vec![r#"{"place":{},"kind":"rule","path":""}"#; 50_000].join(",");
    let text = format!(r#"{opens},"walk":33,"part":0,"last":false,"items":[{items}]}}"#);
    assert!(text.len() > 1_000_000);
    let known = Some(("harness_found".to_owned(), opens.len()));
    assert_eq!(first_type(&text), known);
    assert_eq!(
        first_type(opens),
        known,
        "what comes after is not asked for"
    );
    // white space and a key written with an escape are read as the read after it reads them
    let spaced = "\r\n {\t\"ty\\u0070e\" :\n\"hello\" , \"v\": 30}";
    let looked = spaced.find(" ,").unwrap();
    assert_eq!(first_type(spaced), Some(("hello".to_owned(), looked)));
    // any other frame is looked over whole, and its type is the same either way
    for other in [
        r#"{"walk":1,"type":"harness_found"}"#,
        r#"{"type":7,"id":1}"#,
        r#"{"type":null}"#,
        r#"{"type":["hello"]}"#,
        r#"{"types":"hello"}"#,
        "\u{a0}{\"type\":\"hello\"}",
        r#"["type","hello"]"#,
        r#""type""#,
        "{}",
        "{",
        "",
    ] {
        assert_eq!(first_type(other), None, "{other}");
    }
    for same in [
        text.as_str(),
        spaced,
        r#"{"type":"from_the_future","n":[1,2]}"#,
    ] {
        let first = first_type(same).map(|(kind, _)| kind);
        assert_eq!(first, top(same, false).unwrap().kind, "{same}");
    }
    // what follows the type is no JSON: the read after says so, and the frame keeps its kind
    for (garbage, kind) in [
        (
            r#"{"type":"harness_found","walk":1,"items":[{"place":"#,
            "harness_found",
        ),
        (r#"{"type":"hello","v":30,!!}"#, "hello"),
        (r#"{"type":"hello""#, "hello"),
        (r#"{"type":"dirs","dirs":{}} and more"#, "dirs"),
    ] {
        let unknown = unknown(decode::<ToHub>(garbage));
        assert_eq!((unknown.kind.as_str(), unknown.echo.len()), (kind, 0));
        assert!(unknown.why.starts_with("not JSON: "), "{}", unknown.why);
    }
    // a type that is not known is what the read says first, whatever follows it
    let future = unknown(decode::<ToHub>(r#"{"type":"from_the_future","id":4}"#));
    assert_eq!(future.kind, "from_the_future");
    assert_eq!(Value::Object(future.echo), json!({"id": 4}));
    assert!(future.why.starts_with("unknown variant"), "{}", future.why);
    let broken = unknown(decode::<ToHub>(r#"{"type":"from_the_future" "id":4}"#));
    assert_eq!((broken.kind, broken.echo.len()), (future.kind, 0));
    assert_eq!(broken.why, future.why);
}
