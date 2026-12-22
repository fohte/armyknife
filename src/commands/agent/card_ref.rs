use std::num::ParseIntError;

pub(super) fn parse_seq(value: &str, prefix: &str) -> Result<i64, ParseIntError> {
    // Unsigned, so `todo--2` is rejected instead of read as -2.
    value
        .strip_prefix(prefix)
        .unwrap_or(value)
        .parse::<u32>()
        .map(i64::from)
}
