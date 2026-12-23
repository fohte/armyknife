use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

pub(super) fn transcript_contains_message(path: &Path, expected_message: &str) -> Result<bool> {
    let reader = open_transcript(path)?;
    for line in reader.lines() {
        let line = line?;
        let Ok(record) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if assistant_text(&record).is_some_and(|message| message == expected_message) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn open_transcript(path: &Path) -> Result<Box<dyn BufRead>> {
    let is_compressed = path.extension().and_then(|extension| extension.to_str()) == Some("zst");
    if is_compressed {
        let file =
            File::open(path).with_context(|| format!("open transcript {}", path.display()))?;
        return Ok(Box::new(BufReader::new(zstd::stream::read::Decoder::new(
            file,
        )?)));
    }
    match File::open(path) {
        Ok(file) => Ok(Box::new(BufReader::new(file))),
        Err(_) => {
            let compressed_path = compressed_path(path);
            let compressed = File::open(&compressed_path)
                .with_context(|| format!("open transcript {}", compressed_path.display()))?;
            Ok(Box::new(BufReader::new(zstd::stream::read::Decoder::new(
                compressed,
            )?)))
        }
    }
}

fn compressed_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(".zst");
    PathBuf::from(name)
}

fn assistant_text(record: &Value) -> Option<String> {
    let content = if record.get("type").and_then(Value::as_str) == Some("assistant") {
        record.get("message")?.get("content")?
    } else if record.get("type").and_then(Value::as_str) == Some("response_item")
        && record.pointer("/payload/type")?.as_str() == Some("message")
        && record.pointer("/payload/role")?.as_str() == Some("assistant")
    {
        record.pointer("/payload/content")?
    } else {
        return None;
    };
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => Some(
            blocks
                .iter()
                .filter(|block| {
                    matches!(
                        block.get("type").and_then(Value::as_str),
                        Some("text" | "input_text" | "output_text")
                    )
                })
                .filter_map(|block| block.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::assistant_text;

    #[rstest]
    #[case::claude(serde_json::json!({"type":"assistant","message":{"content":[{"type":"text","text":"hello"}]}}), Some("hello".to_string()))]
    #[case::codex(serde_json::json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"hello"}]}}), Some("hello".to_string()))]
    #[case::user(serde_json::json!({"type":"user","message":{"content":"hello"}}), None)]
    fn extracts_assistant_message(
        #[case] record: serde_json::Value,
        #[case] expected: Option<String>,
    ) {
        assert_eq!(assistant_text(&record), expected);
    }
}
