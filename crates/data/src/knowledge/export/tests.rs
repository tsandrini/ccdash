use super::*;

#[test]
fn links_out_of_the_selection_are_spelled_out() {
    let keep = |slug: &str| slug == "here";
    let title = |slug: &str| (slug == "there").then(|| "The other note".to_owned());
    assert_eq!(
        spell_links(
            "see [[here]], [[there]], [[there|that one]] and [[gone]]; [[Not A Slug]] stays",
            keep,
            title
        ),
        "see [[here]], The other note, that one and gone; [[Not A Slug]] stays"
    );
    assert_eq!(spell_links("no links", keep, title), "no links");
    assert_eq!(spell_links("", keep, title), "");
}

#[test]
fn crc32_matches_the_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(b""), 0);
}

#[test]
fn the_archive_has_one_entry_per_file() {
    let data = zip(&[
        ("a.md".into(), b"one".to_vec()),
        ("b/č.md".into(), b"two".to_vec()),
    ]);
    assert_eq!(&data[..4], &LOCAL_HEADER.to_le_bytes());
    let end = data.len() - 22;
    assert_eq!(&data[end..end + 4], &END_OF_CENTRAL.to_le_bytes());
    assert_eq!(u16::from_le_bytes([data[end + 10], data[end + 11]]), 2);
}
