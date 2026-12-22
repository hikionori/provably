use std::ops::Range;

pub fn next_u8(mut iter: Range<u8>) -> (Option<u8>, u8) {
    (iter.next(), iter.start)
}

pub fn next_i8(mut iter: Range<i8>) -> (Option<i8>, i8) {
    (iter.next(), iter.start)
}
