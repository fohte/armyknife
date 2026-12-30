use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Map, Value, json};

pub(crate) fn json_schema(field_name: &str, pattern: &str) -> String {
    let mut properties = Map::new();
    properties.insert(
        field_name.to_string(),
        json!({
            "type": "string",
            "pattern": pattern,
        }),
    );

    json!({
        "type": "object",
        "properties": properties,
        "required": [field_name],
        "additionalProperties": false,
    })
    .to_string()
}

pub(crate) fn parse_json_field(response: &[u8], field_name: &str, pattern: &str) -> Result<String> {
    let value: Value = serde_json::from_slice(response).context("response was not valid JSON")?;
    extract_field(&value, field_name, pattern)
}

pub(crate) fn parse_claude_response(
    response: &[u8],
    field_name: &str,
    pattern: &str,
) -> Result<String> {
    let value: Value =
        serde_json::from_slice(response).context("claude response was not valid JSON")?;
    let structured_output = value
        .get("structured_output")
        .context("claude response did not include structured_output")?;
    extract_field(structured_output, field_name, pattern)
}

fn extract_field(value: &Value, field_name: &str, pattern: &str) -> Result<String> {
    let field = value
        .get(field_name)
        .with_context(|| format!("structured output is missing field '{field_name}'"))?;
    validate_field(field, field_name, pattern)
}

fn validate_field(value: &Value, field_name: &str, pattern: &str) -> Result<String> {
    let value = value
        .as_str()
        .with_context(|| format!("structured output field '{field_name}' is not a string"))?;
    let pattern = Regex::new(pattern)
        .with_context(|| format!("invalid pattern for structured output field '{field_name}'"))?;

    if !pattern.is_match(value) {
        bail!("structured output field '{field_name}' does not match its required pattern");
    }

    Ok(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::rstest;

    #[test]
    fn json_schema_uses_the_requested_field_and_pattern() {
        let schema: Value = serde_json::from_str(&json_schema("title", r"^\S[^\r\n]{0,39}$"))
            .expect("schema should be valid JSON");

        assert_eq!(
            schema,
            json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "pattern": r"^\S[^\r\n]{0,39}$",
                    },
                },
                "required": ["title"],
                "additionalProperties": false,
            }),
        );
    }

    #[rstest]
    #[case::valid_title(
        r#"{"title":"Example title"}"#,
        "title",
        r"^\S[^\r\n]{0,39}$",
        Some("Example title")
    )]
    #[case::valid_branch(
        r#"{"branch_name":"fix-auth-flow"}"#,
        "branch_name",
        r"^[a-z0-9]+(-[a-z0-9]+){1,5}$",
        Some("fix-auth-flow")
    )]
    #[case::missing_field(r#"{"summary":"Example title"}"#, "title", r"^\S[^\r\n]{0,39}$", None)]
    #[case::non_string_field(r#"{"title":42}"#, "title", r"^\S[^\r\n]{0,39}$", None)]
    #[case::value_does_not_match_pattern(
        r#"{"branch_name":"demo/task"}"#,
        "branch_name",
        r"^[a-z0-9]+(-[a-z0-9]+){1,5}$",
        None
    )]
    fn parse_json_field_validates_schema_value(
        #[case] response: &str,
        #[case] field_name: &str,
        #[case] pattern: &str,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            parse_json_field(response.as_bytes(), field_name, pattern).ok(),
            expected.map(str::to_string),
        );
    }

    #[rstest]
    #[case::maximum_length("x".repeat(40), true)]
    #[case::over_maximum_length("x".repeat(41), false)]
    #[case::multiline(indoc! {"
        Example
        Title"}.to_string(), false)]
    #[case::empty(String::new(), false)]
    #[case::whitespace_only(" ".to_string(), false)]
    #[case::leading_whitespace(" Example title".to_string(), false)]
    fn title_pattern_enforces_length_and_line_boundaries(
        #[case] value: String,
        #[case] expected_valid: bool,
    ) {
        let response = json!({ "title": value }).to_string();

        assert_eq!(
            parse_json_field(response.as_bytes(), "title", r"^\S[^\r\n]{0,39}$").is_ok(),
            expected_valid,
        );
    }

    #[rstest]
    #[case::valid_structured_output(
        br#"{"structured_output":{"title":"Example title"},"result":"Unstructured text"}"#,
        Some("Example title")
    )]
    #[case::missing_structured_output(br#"{"result":"Example title"}"#, None)]
    #[case::missing_title_field(br#"{"structured_output":{"summary":"Example title"}}"#, None)]
    fn parse_claude_response_uses_only_the_structured_field(
        #[case] response: &[u8],
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(
            parse_claude_response(response, "title", r"^\S[^\r\n]{0,39}$").ok(),
            expected.map(str::to_string),
        );
    }
}
