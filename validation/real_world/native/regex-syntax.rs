use regex_syntax::utf8::{Utf8Range, Utf8Sequences};

#[test]
fn ascii_ranges() {
    for start in 0..=127u8 {
        for end in start..=127u8 {
            let mut ranges = Utf8Sequences::new(char::from(start), char::from(end));
            let seq = ranges.next().unwrap();
            assert_eq!(seq.as_slice(), &[Utf8Range { start, end }]);
            assert!(ranges.next().is_none());
        }
    }
}
