/// Compares comment and reply bodies after normalizing line endings and surrounding whitespace.
/// GitHub may add a trailing newline or return CRLF, which otherwise makes the same body appear different.
pub(crate) fn comment_bodies_equal(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim() == b.replace("\r\n", "\n").trim()
}

#[cfg(test)]
mod tests {
    use super::comment_bodies_equal;
    use rstest::rstest;

    #[rstest]
    #[case::trimmed(" body ".to_owned(), "body".to_owned(), true)]
    #[case::different_content("first".to_owned(), "second".to_owned(), false)]
    #[case::crlf_and_trailing_newline(
        format!("first{}second{}", char::from(10), char::from(10)),
        format!("first{}{}second", char::from(13), char::from(10)),
        true,
    )]
    fn test_comment_bodies_equal(
        #[case] left: String,
        #[case] right: String,
        #[case] expected: bool,
    ) {
        assert_eq!(comment_bodies_equal(&left, &right), expected);
    }
}
