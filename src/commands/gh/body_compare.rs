/// Shared by issue comments and PR replies so retry detection uses one body comparison rule.
pub(crate) fn comment_bodies_equal(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim() == b.replace("\r\n", "\n").trim()
}

#[cfg(test)]
mod tests {
    use super::comment_bodies_equal;
    use rstest::rstest;

    #[rstest]
    #[case::trimmed(" body ", "body", true)]
    #[case::different_content("first", "second", false)]
    fn test_comment_bodies_equal(#[case] left: &str, #[case] right: &str, #[case] expected: bool) {
        assert_eq!(comment_bodies_equal(left, right), expected);
    }

    #[test]
    fn test_comment_bodies_equal_normalizes_line_endings_and_trailing_newline() {
        let line_feed = char::from(10).to_string();
        let carriage_return_line_feed = [char::from(13), char::from(10)]
            .into_iter()
            .collect::<String>();
        let local = ["first", "second"].join(&line_feed);
        let remote = ["first", "second"].join(&carriage_return_line_feed);
        let expected = true;

        assert_eq!(
            comment_bodies_equal(&local, &format!("{remote}{line_feed}")),
            expected,
        );
    }
}
