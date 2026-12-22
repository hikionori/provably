#[test]
fn decimal_boundaries() {
    let mut buffer = itoa::Buffer::new();
    for p in 0..=38 {
        let n = 10u128.pow(p);
        for value in [n - 1, n, n + 1, u128::MAX - n] {
            assert_eq!(buffer.format(value), value.to_string());
        }
    }
    for value in 0..10000u32 {
        assert_eq!(buffer.format(value), value.to_string());
    }
}
