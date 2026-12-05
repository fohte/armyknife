use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use super::super::types::Engine;
use crate::shared::cache;
use anyhow::{Context, Result};
use clap::ValueEnum;

/// Directory name for storing resurrect state files.
const RESURRECT_STATE_DIR: &str = "resurrect";

/// File name for the resurrect state file.
const RESURRECT_STATE_FILE: &str = "pane_sessions.txt";

/// Session metadata captured for one pane during the pre-save hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SavedPaneSession {
    pub(super) session_name: String,
    pub(super) window_index: u32,
    pub(super) pane_index: u32,
    pub(super) session_id: String,
    pub(super) ancestor_session_ids: Vec<String>,
    pub(super) engine: Engine,
    pub(super) launched_with_vibe: bool,
    pub(super) work_type: Option<String>,
}

/// Session metadata restored by pane position from the state file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::commands::agent) struct RestoredPaneSession {
    pub(in crate::commands::agent) session_id: String,
    pub(in crate::commands::agent) ancestor_session_ids: Vec<String>,
    pub(in crate::commands::agent) engine: Option<Engine>,
    pub(in crate::commands::agent) launched_with_vibe: bool,
    pub(in crate::commands::agent) work_type: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedStateLine<'a> {
    pane_position: &'a str,
    session_id: &'a str,
    ancestor_session_ids: Vec<String>,
    engine: Option<Engine>,
    launched_with_vibe: bool,
    work_type: Option<String>,
}
/// Returns the path to the resurrect state file.
pub(super) fn state_file_path() -> Result<PathBuf> {
    let base_dir =
        cache::base_dir().ok_or_else(|| anyhow::anyhow!("Could not determine cache directory"))?;
    Ok(base_dir
        .join("cc")
        .join(RESURRECT_STATE_DIR)
        .join(RESURRECT_STATE_FILE))
}

/// Parses a state file line into its pane metadata.
/// Columns after the session ID are optional for backwards compatibility.
fn parse_state_line(line: &str) -> Option<ParsedStateLine<'_>> {
    if line.is_empty() {
        return None;
    }
    match line.split('\t').collect::<Vec<_>>().as_slice() {
        [pane_position, session_id] => Some(ParsedStateLine {
            pane_position,
            session_id,
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        }),
        [pane_position, session_id, ancestor_ids] => Some(ParsedStateLine {
            pane_position,
            session_id,
            ancestor_session_ids: parse_ancestor_ids(ancestor_ids),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        }),
        [pane_position, session_id, ancestor_ids, engine] => Some(ParsedStateLine {
            pane_position,
            session_id,
            ancestor_session_ids: parse_ancestor_ids(ancestor_ids),
            engine: Some(Engine::from_str(engine, false).ok()?),
            launched_with_vibe: false,
            work_type: None,
        }),
        [
            pane_position,
            session_id,
            ancestor_ids,
            engine,
            launched_with_vibe,
        ] => Some(ParsedStateLine {
            pane_position,
            session_id,
            ancestor_session_ids: parse_ancestor_ids(ancestor_ids),
            engine: Some(Engine::from_str(engine, false).ok()?),
            launched_with_vibe: match *launched_with_vibe {
                "1" | "true" => true,
                "0" | "false" => false,
                _ => return None,
            },
            work_type: None,
        }),
        [
            pane_position,
            session_id,
            ancestor_ids,
            engine,
            launched_with_vibe,
            work_type,
        ] => Some(ParsedStateLine {
            pane_position,
            session_id,
            ancestor_session_ids: parse_ancestor_ids(ancestor_ids),
            engine: Some(Engine::from_str(engine, false).ok()?),
            launched_with_vibe: match *launched_with_vibe {
                "1" | "true" => true,
                "0" | "false" => false,
                _ => return None,
            },
            work_type: parse_work_type(work_type)?,
        }),
        _ => None,
    }
}

fn parse_ancestor_ids(s: &str) -> Vec<String> {
    if s.is_empty() {
        Vec::new()
    } else {
        s.split(',').map(String::from).collect()
    }
}

fn parse_work_type(s: &str) -> Option<Option<String>> {
    if s.is_empty() {
        return Some(None);
    }
    serde_json::from_str(s).ok()
}

/// Formats a pane position for state file.
/// Format: "session_name:window_index.pane_index"
pub(super) fn format_pane_position(
    session_name: &str,
    window_index: u32,
    pane_index: u32,
) -> String {
    format!("{}:{}.{}", session_name, window_index, pane_index)
}

pub(super) fn format_engine(engine: Engine) -> &'static str {
    match engine {
        Engine::Claude => "claude",
        Engine::Codex => "codex",
    }
}

/// Writes pane sessions to a state file.
pub(super) fn write_state_file(
    state_file: &PathBuf,
    pane_sessions: &[SavedPaneSession],
) -> Result<()> {
    // Ensure parent directory exists
    if let Some(parent) = state_file.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory: {}", parent.display()))?;
    }

    let mut file = fs::File::create(state_file)
        .with_context(|| format!("Failed to create state file: {}", state_file.display()))?;

    for pane_session in pane_sessions {
        let pane_position = format_pane_position(
            &pane_session.session_name,
            pane_session.window_index,
            pane_session.pane_index,
        );
        let work_type = serde_json::to_string(&pane_session.work_type)?;
        writeln!(
            file,
            "{}\t{}\t{}\t{}\t{}\t{}",
            pane_position,
            pane_session.session_id,
            pane_session.ancestor_session_ids.join(","),
            format_engine(pane_session.engine),
            if pane_session.launched_with_vibe {
                "1"
            } else {
                "0"
            },
            work_type,
        )?;
    }

    Ok(())
}

/// Reads pane sessions from a state file.
/// Returns a map of pane position to its restored session metadata.
pub(super) fn read_state_file(
    state_file: &PathBuf,
) -> Result<HashMap<String, RestoredPaneSession>> {
    let file = fs::File::open(state_file)
        .with_context(|| format!("Failed to open state file: {}", state_file.display()))?;
    read_state_file_from(file)
}

/// Reads the previous state file, treating a file that has not been created yet as empty.
pub(super) fn read_previous_state_file(
    state_file: &Path,
) -> Result<HashMap<String, RestoredPaneSession>> {
    let file = match fs::File::open(state_file) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("Failed to open state file: {}", state_file.display()));
        }
    };
    read_state_file_from(file)
}

fn read_state_file_from(file: fs::File) -> Result<HashMap<String, RestoredPaneSession>> {
    let reader = BufReader::new(file);

    let mut pane_sessions = HashMap::new();
    for line in reader.lines() {
        let line = line?;
        if let Some(parsed) = parse_state_line(&line) {
            pane_sessions.insert(
                parsed.pane_position.to_string(),
                RestoredPaneSession {
                    session_id: parsed.session_id.to_string(),
                    ancestor_session_ids: parsed.ancestor_session_ids,
                    engine: parsed.engine,
                    launched_with_vibe: parsed.launched_with_vibe,
                    work_type: parsed.work_type,
                },
            );
        }
    }

    Ok(pane_sessions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::rstest;
    use tempfile::TempDir;
    #[test]
    fn state_file_path_is_under_cache_dir() {
        let path = state_file_path().expect("should return path");
        assert!(path.ends_with("cc/resurrect/pane_sessions.txt"));
    }

    #[rstest]
    #[case::valid_line_no_ancestors(
        "main:0.1\tabc-123",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::valid_uuid(
        "work:2.0\t550e8400-e29b-41d4-a716-446655440000",
        Some(ParsedStateLine {
            pane_position: "work:2.0",
            session_id: "550e8400-e29b-41d4-a716-446655440000",
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::session_with_slash(
        "fohte/repo:1.2\txyz-456",
        Some(ParsedStateLine {
            pane_position: "fohte/repo:1.2",
            session_id: "xyz-456",
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::with_ancestors(
        "main:0.1\tabc-123\troot-1,parent-1",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: vec!["root-1".to_string(), "parent-1".to_string()],
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::with_empty_ancestors_field(
        "main:0.1\tabc-123\t",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: Vec::new(),
            engine: None,
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::with_codex_engine(
        "main:0.1\tabc-123\troot-1\tcodex",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: vec!["root-1".to_string()],
            engine: Some(Engine::Codex),
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::with_vibe_launch(
        "main:0.1\tabc-123\troot-1\tclaude\t1",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: vec!["root-1".to_string()],
            engine: Some(Engine::Claude),
            launched_with_vibe: true,
            work_type: None,
        })
    )]
    #[case::with_work_type(
        "main:0.1\tabc-123\troot-1\tclaude\t0\t\"debugging\"",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: vec!["root-1".to_string()],
            engine: Some(Engine::Claude),
            launched_with_vibe: false,
            work_type: Some("debugging".to_string()),
        })
    )]
    #[case::empty_work_type(
        "main:0.1\tabc-123\troot-1\tclaude\t0\tnull",
        Some(ParsedStateLine {
            pane_position: "main:0.1",
            session_id: "abc-123",
            ancestor_session_ids: vec!["root-1".to_string()],
            engine: Some(Engine::Claude),
            launched_with_vibe: false,
            work_type: None,
        })
    )]
    #[case::missing_tab("main:0.1abc-123", None)]
    #[case::unknown_engine("main:0.1\tabc-123\t\tunknown", None)]
    #[case::too_many_tabs("main:0.1\tabc\t123\textra", None)]
    #[case::empty_line("", None)]
    fn test_parse_state_line(#[case] line: &str, #[case] expected: Option<ParsedStateLine<'_>>) {
        assert_eq!(parse_state_line(line), expected);
    }

    #[rstest]
    #[case::simple("main", 0, 1, "main:0.1")]
    #[case::high_indices("work", 10, 5, "work:10.5")]
    #[case::session_with_slash("fohte/repo", 1, 2, "fohte/repo:1.2")]
    fn test_format_pane_position(
        #[case] session_name: &str,
        #[case] window_index: u32,
        #[case] pane_index: u32,
        #[case] expected: &str,
    ) {
        assert_eq!(
            format_pane_position(session_name, window_index, pane_index),
            expected
        );
    }

    #[test]
    fn write_and_read_state_file_roundtrip() {
        let temp_dir = TempDir::new().expect("should create temp dir");
        let state_file = temp_dir.path().join("pane_sessions.txt");

        let pane_sessions = vec![
            SavedPaneSession {
                session_name: "main".to_string(),
                window_index: 0,
                pane_index: 1,
                session_id: "abc-123".to_string(),
                ancestor_session_ids: Vec::new(),
                engine: Engine::Claude,
                launched_with_vibe: false,
                work_type: Some("debugging\tactivity\ninspection".to_string()),
            },
            SavedPaneSession {
                session_name: "work".to_string(),
                window_index: 2,
                pane_index: 0,
                session_id: "def-456".to_string(),
                ancestor_session_ids: vec!["root-1".to_string(), "parent-1".to_string()],
                engine: Engine::Codex,
                launched_with_vibe: true,
                work_type: None,
            },
            SavedPaneSession {
                session_name: "fohte/repo".to_string(),
                window_index: 1,
                pane_index: 2,
                session_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
                ancestor_session_ids: Vec::new(),
                engine: Engine::Claude,
                launched_with_vibe: false,
                work_type: None,
            },
        ];

        write_state_file(&state_file, &pane_sessions).expect("should write state file");

        let read_sessions = read_state_file(&state_file).expect("should read state file");

        assert_eq!(
            read_sessions,
            HashMap::from([
                (
                    "main:0.1".to_string(),
                    RestoredPaneSession {
                        session_id: "abc-123".to_string(),
                        ancestor_session_ids: Vec::new(),
                        engine: Some(Engine::Claude),
                        launched_with_vibe: false,
                        work_type: Some("debugging\tactivity\ninspection".to_string()),
                    }
                ),
                (
                    "work:2.0".to_string(),
                    RestoredPaneSession {
                        session_id: "def-456".to_string(),
                        ancestor_session_ids: vec!["root-1".to_string(), "parent-1".to_string()],
                        engine: Some(Engine::Codex),
                        launched_with_vibe: true,
                        work_type: None,
                    }
                ),
                (
                    "fohte/repo:1.2".to_string(),
                    RestoredPaneSession {
                        session_id: "550e8400-e29b-41d4-a716-446655440000".to_string(),
                        ancestor_session_ids: Vec::new(),
                        engine: Some(Engine::Claude),
                        launched_with_vibe: false,
                        work_type: None,
                    }
                ),
            ])
        );
    }

    #[test]
    fn write_state_file_creates_parent_directories() {
        let temp_dir = TempDir::new().expect("should create temp dir");
        let state_file = temp_dir.path().join("nested").join("dir").join("state.txt");

        let pane_sessions = vec![SavedPaneSession {
            session_name: "main".to_string(),
            window_index: 0,
            pane_index: 0,
            session_id: "session-id".to_string(),
            ancestor_session_ids: Vec::new(),
            engine: Engine::Claude,
            launched_with_vibe: false,
            work_type: None,
        }];

        write_state_file(&state_file, &pane_sessions).expect("should write state file");
        assert_eq!(
            read_state_file(&state_file).expect("should read state file"),
            HashMap::from([(
                "main:0.0".to_string(),
                RestoredPaneSession {
                    session_id: "session-id".to_string(),
                    ancestor_session_ids: Vec::new(),
                    engine: Some(Engine::Claude),
                    launched_with_vibe: false,
                    work_type: None,
                },
            )])
        );
    }

    #[test]
    fn read_state_file_skips_malformed_lines() {
        let temp_dir = TempDir::new().expect("should create temp dir");
        let state_file = temp_dir.path().join("state.txt");

        // Write a file with some malformed lines
        fs::write(
            &state_file,
            indoc! {"
                main:0.1\tabc-123
                malformed line

                work:2.0\tdef-456\troot-1
                work-codex:3.0\tghi-789\troot-2\tcodex
                extra\ttabs\there\ttoo\tmany
            "},
        )
        .expect("should write file");

        let sessions = read_state_file(&state_file).expect("should read state file");

        assert_eq!(
            sessions,
            HashMap::from([
                (
                    "main:0.1".to_string(),
                    RestoredPaneSession {
                        session_id: "abc-123".to_string(),
                        ancestor_session_ids: Vec::new(),
                        engine: None,
                        launched_with_vibe: false,
                        work_type: None,
                    }
                ),
                (
                    "work:2.0".to_string(),
                    RestoredPaneSession {
                        session_id: "def-456".to_string(),
                        ancestor_session_ids: vec!["root-1".to_string()],
                        engine: None,
                        launched_with_vibe: false,
                        work_type: None,
                    }
                ),
                (
                    "work-codex:3.0".to_string(),
                    RestoredPaneSession {
                        session_id: "ghi-789".to_string(),
                        ancestor_session_ids: vec!["root-2".to_string()],
                        engine: Some(Engine::Codex),
                        launched_with_vibe: false,
                        work_type: None,
                    }
                ),
            ])
        );
    }

    #[test]
    fn read_state_file_returns_empty_map_for_empty_file() {
        let temp_dir = TempDir::new().expect("should create temp dir");
        let state_file = temp_dir.path().join("state.txt");

        fs::write(&state_file, "").expect("should write file");

        let sessions = read_state_file(&state_file).expect("should read state file");

        assert_eq!(sessions, HashMap::new());
    }

    #[test]
    fn read_previous_state_file_returns_empty_map_when_file_is_missing() {
        let temp_dir = TempDir::new().expect("should create temp dir");
        let state_file = temp_dir.path().join("missing.txt");

        assert_eq!(
            read_previous_state_file(&state_file).expect("should read missing state file"),
            HashMap::new(),
        );
    }
}
