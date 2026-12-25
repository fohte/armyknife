//! Asks Claude Code which model and effort it applies, over its stream-json
//! control protocol, without sending a prompt.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::shared::command;

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub(super) struct AppliedSettings {
    pub(super) model: String,
    pub(super) effort: Option<String>,
}

/// What Claude Code applies with no model selected, and after selecting each
/// alias. A missing entry could not be asked.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ClaudeDefaults {
    pub(super) default: Option<AppliedSettings>,
    pub(super) by_alias: HashMap<&'static str, AppliedSettings>,
}

struct ClaudeProcess(Child);

impl Drop for ClaudeProcess {
    fn drop(&mut self) {
        // The whole group, so that a wrapper script leaves no process behind.
        if let Ok(group) = libc::pid_t::try_from(self.0.id()) {
            // SAFETY: the child is not reaped yet, so its group ID cannot have been reused.
            let _ = unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = self.0.wait();
    }
}

pub(super) fn query(aliases: &[&'static str]) -> ClaudeDefaults {
    query_process(aliases).unwrap_or_else(|error| {
        tracing::warn!(
            error = %format!("{error:#}"),
            "failed to ask claude for its default model and effort"
        );
        ClaudeDefaults::default()
    })
}

fn query_process(aliases: &[&'static str]) -> anyhow::Result<ClaudeDefaults> {
    let deadline = Instant::now() + TIMEOUT;
    let child = command::new("claude")
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--setting-sources",
            "user",
            "--settings",
            r#"{"disableAllHooks":true}"#,
        ])
        .env_remove("CLAUDECODE")
        // Print mode applies a directory's settings without asking for trust.
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .context("failed to start claude")?;
    let mut process = ClaudeProcess(child);
    let mut stdin = process.0.stdin.take().context("claude has no stdin")?;
    let stdout = process.0.stdout.take().context("claude has no stdout")?;
    let stderr = process.0.stderr.take().context("claude has no stderr")?;

    let (sender, lines) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            tracing::warn!(%line, "claude wrote to stderr");
        }
    });

    let mut request_id = 0;
    let defaults = collect(aliases, |request| {
        request_id += 1;
        exchange(&mut stdin, &lines, deadline, request_id, request)
    })?;
    // Lets claude exit by itself before `process` kills it.
    drop(stdin);
    while lines
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .is_ok()
    {}
    Ok(defaults)
}

fn collect(
    aliases: &[&'static str],
    mut request: impl FnMut(Value) -> anyhow::Result<Value>,
) -> anyhow::Result<ClaudeDefaults> {
    let default = applied_settings(&mut request)?;
    let mut by_alias = HashMap::new();
    for &alias in aliases {
        // A rejected `set_model` leaves the previous model selected, so its
        // settings must not be read as this alias's.
        let applied = request(json!({ "subtype": "set_model", "model": alias }))
            .and_then(|_| applied_settings(&mut request));
        match applied {
            Ok(applied) => {
                by_alias.insert(alias, applied);
            }
            Err(error) => tracing::warn!(
                alias,
                error = %format!("{error:#}"),
                "failed to ask claude about a model"
            ),
        }
    }
    Ok(ClaudeDefaults {
        default: Some(default),
        by_alias,
    })
}

fn applied_settings(
    request: &mut impl FnMut(Value) -> anyhow::Result<Value>,
) -> anyhow::Result<AppliedSettings> {
    #[derive(Deserialize)]
    struct Settings {
        applied: AppliedSettings,
    }
    let response = request(json!({ "subtype": "get_settings" }))?;
    serde_json::from_value::<Settings>(response)
        .map(|settings| settings.applied)
        .context("unexpected get_settings response from claude")
}

/// Sends one control request and waits for its response. Requests must not be
/// sent ahead: claude can answer a later `get_settings` before `set_model`.
fn exchange(
    stdin: &mut impl Write,
    lines: &Receiver<String>,
    deadline: Instant,
    request_id: u32,
    request: Value,
) -> anyhow::Result<Value> {
    let request_id = request_id.to_string();
    writeln!(
        stdin,
        "{}",
        json!({ "type": "control_request", "request_id": request_id, "request": request })
    )
    .context("failed to write to claude")?;
    loop {
        let line = lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .context("no response from claude")?;
        let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["type"] != "control_response" || message["response"]["request_id"] != request_id
        {
            continue;
        }
        if message["response"]["subtype"] != "success" {
            bail!(
                "claude rejected the request: {}",
                message["response"]["error"]
            );
        }
        return Ok(message["response"]["response"].take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::rstest;

    fn applied(model: &str, effort: Option<&str>) -> AppliedSettings {
        AppliedSettings {
            model: model.to_string(),
            effort: effort.map(str::to_string),
        }
    }

    #[test]
    fn asks_for_the_default_and_then_each_alias() {
        let mut selected = "fixture-default".to_string();
        let mut requests = Vec::new();

        let defaults = collect(&["alias-one", "alias-rejected", "alias-two"], |request| {
            requests.push(request.clone());
            match request["model"].as_str() {
                Some("alias-rejected") => bail!("rejected"),
                Some(model) => {
                    selected = format!("{model}-id");
                    Ok(Value::Null)
                }
                None => Ok(json!({ "applied": { "model": selected, "effort": "high" } })),
            }
        })
        .unwrap();

        assert_eq!(
            (defaults, requests),
            (
                ClaudeDefaults {
                    default: Some(applied("fixture-default", Some("high"))),
                    by_alias: HashMap::from([
                        ("alias-one", applied("alias-one-id", Some("high"))),
                        ("alias-two", applied("alias-two-id", Some("high"))),
                    ]),
                },
                vec![
                    json!({ "subtype": "get_settings" }),
                    json!({ "subtype": "set_model", "model": "alias-one" }),
                    json!({ "subtype": "get_settings" }),
                    json!({ "subtype": "set_model", "model": "alias-rejected" }),
                    json!({ "subtype": "set_model", "model": "alias-two" }),
                    json!({ "subtype": "get_settings" }),
                ],
            ),
        );
    }

    #[rstest]
    #[case::no_applied_settings(json!({}))]
    #[case::response_is_not_an_object(json!("applied"))]
    #[case::model_is_not_a_string(json!({ "applied": { "model": 1 } }))]
    fn fails_on_an_unexpected_settings_shape(#[case] response: Value) {
        let result = collect(&["alias-one"], |_| Ok(response.clone()));

        assert_eq!(
            result.map_err(|error| error.to_string()),
            Err("unexpected get_settings response from claude".to_string()),
        );
    }

    fn run_exchange(output: &str, keep_open: bool) -> (Result<Value, String>, Value) {
        let (sender, lines) = mpsc::channel();
        for line in output.lines() {
            sender.send(line.to_string()).unwrap();
        }
        let _sender = keep_open.then_some(sender);
        let mut stdin = Vec::new();
        let result = exchange(
            &mut stdin,
            &lines,
            Instant::now(),
            2,
            json!({ "subtype": "get_settings" }),
        );
        (
            result.map_err(|error| format!("{error:#}")),
            serde_json::from_slice(&stdin).unwrap(),
        )
    }

    #[rstest]
    #[case::skips_unrelated_lines(
        indoc! {r#"
            not json
            {"type":"system","subtype":"init"}
            {"type":"control_response","response":{"subtype":"success","request_id":"1","response":{"stale":true}}}
            {"type":"control_response","response":{"subtype":"success","request_id":"2","response":{"fresh":true}}}
        "#},
        true,
        Ok(json!({ "fresh": true }))
    )]
    #[case::rejected(
        r#"{"type":"control_response","response":{"subtype":"error","request_id":"2","error":"unsupported"}}"#,
        true,
        Err(r#"claude rejected the request: "unsupported""#.to_string())
    )]
    #[case::timed_out(
        "",
        true,
        Err("no response from claude: timed out waiting on channel".to_string())
    )]
    #[case::exited(
        "",
        false,
        Err("no response from claude: channel is empty and sending half is disconnected".to_string())
    )]
    fn exchanges_one_control_request(
        #[case] output: &str,
        #[case] keep_open: bool,
        #[case] expected: Result<Value, String>,
    ) {
        assert_eq!(
            run_exchange(output, keep_open),
            (
                expected,
                json!({
                    "type": "control_request",
                    "request_id": "2",
                    "request": { "subtype": "get_settings" },
                }),
            ),
        );
    }
}
