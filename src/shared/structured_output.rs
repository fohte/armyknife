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

pub(crate) fn extract_field(value: &Value, field_name: &str, pattern: &str) -> Result<String> {
    let field = value
        .get(field_name)
        .with_context(|| format!("structured output is missing field '{field_name}'"))?;
    validate_field(field, field_name, pattern)
}

pub(crate) fn validate_field(value: &Value, field_name: &str, pattern: &str) -> Result<String> {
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
    use rstest::rstest;

    #[test]
    fn json_schema_uses_the_requested_field_and_pattern() {
        let schema: Value = serde_json::from_str(&json_schema("title", r"^[^\r\n]{1,40}$"))
            .expect("schema should be valid JSON");

        assert_eq!(
            schema,
            json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "pattern": r"^[^\r\n]{1,40}$",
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
        r"^[^\r\n]{1,40}$",
        Some("Example title")
    )]
    #[case::valid_branch(
        r#"{"branch_name":"fix-auth-flow"}"#,
        "branch_name",
        r"^[a-z0-9]+(-[a-z0-9]+){1,5}$",
        Some("fix-auth-flow")
    )]
    #[case::missing_field(r#"{"summary":"Example title"}"#, "title", r"^[^\r\n]{1,40}$", None)]
    #[case::non_string_field(r#"{"title":42}"#, "title", r"^[^\r\n]{1,40}$", None)]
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

    #[test]
    fn title_pattern_enforces_length_and_line_boundaries() {
        let pattern = r"^[^\r\n]{1,40}$";
        let max_length = "x".repeat(40);
        let too_long = "x".repeat(41);
        let multiline = "Example\nTitle".to_string();
        let empty = String::new();
        let whitespace_only = " ".to_string();
        let padded = " Example title ".to_string();
        let validate = |value| validate_field(&Value::String(value), "title", pattern).ok();

        assert_eq!(
            (
                validate(max_length.clone()),
                validate(too_long),
                validate(multiline),
                validate(empty),
                validate(whitespace_only.clone()),
                validate(padded.clone()),
            ),
            (
                Some(max_length),
                None,
                None,
                None,
                Some(whitespace_only),
                Some(padded),
            ),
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
            parse_claude_response(response, "title", r"^[^\r\n]{1,40}$").ok(),
            expected.map(str::to_string),
        );
    }
}
