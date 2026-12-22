/// Normalize body text for comparison.
///
/// Collapses CRLF to LF and strips trailing newlines, spaces, and tabs.
/// Leading whitespace is intentionally preserved because indentation can be
/// semantically significant in markdown (e.g., indented code blocks).
pub(crate) fn normalize_body_for_compare(body: &str) -> String {
    body.replace("\r\n", "\n")
        .trim_end_matches(['\n', '\r', ' ', '\t'])
        .to_string()
}

/// Returns true if the two bodies are equal after normalization.
pub(crate) fn bodies_equal(a: &str, b: &str) -> bool {
    normalize_body_for_compare(a) == normalize_body_for_compare(b)
}
