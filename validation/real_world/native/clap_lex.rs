use clap_lex::{RawArgs, SeekFrom};
use std::ffi::OsStr;

#[test]
fn cursor_and_values() {
    let raw = RawArgs::new(["--limit=42", "-1.25e2", "-v", "--", "-"]);
    let mut cursor = raw.cursor();
    let (name, value) = raw.next(&mut cursor).unwrap().to_long().unwrap();
    assert_eq!(name, Ok("limit"));
    assert_eq!(value, Some(OsStr::new("42")));
    assert!(raw.next(&mut cursor).unwrap().is_negative_number());
    assert!(raw.next(&mut cursor).unwrap().is_short());
    assert!(raw.next(&mut cursor).unwrap().is_escape());
    assert!(raw.next(&mut cursor).unwrap().is_stdio());
    assert!(raw.is_end(&cursor));
    raw.seek(&mut cursor, SeekFrom::Start(0));
    assert!(raw.peek(&cursor).unwrap().is_long());
    assert_eq!(raw.remaining(&mut cursor).count(), 5);
}

#[test]
fn numbers() {
    for (arg, expected) in [
        ("-3", true),
        ("-0.3", true),
        ("-2E5", true),
        ("-1e", false),
        ("-.4", false),
        ("-1..0", false),
        ("2", false),
    ] {
        let raw = RawArgs::new([arg]);
        let part = raw.next(&mut raw.cursor()).unwrap();
        assert_eq!(part.is_negative_number(), expected, "{arg}");
    }
}
