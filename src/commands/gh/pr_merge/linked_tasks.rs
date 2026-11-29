use crate::infra::tq::{TqClient, TqGithubResolve, TqGithubResolvedTask};

#[derive(Debug, PartialEq, Eq)]
enum LinkedTaskOutput {
    Silent,
    Task(String),
    Warning(String),
}

pub(super) async fn report_linked_task(pr_url: &str) {
    let Some(client) = TqClient::detect() else {
        return;
    };

    let output = render_lookup_result(
        pr_url,
        client
            .resolve_github_url(pr_url)
            .await
            .map_err(|error| error.to_string()),
    );
    match output {
        LinkedTaskOutput::Silent => {}
        LinkedTaskOutput::Task(task) => println!("{task}"),
        LinkedTaskOutput::Warning(warning) => eprintln!("Warning: {warning}"),
    }
}

fn render_lookup_result(pr_url: &str, result: Result<TqGithubResolve, String>) -> LinkedTaskOutput {
    match result {
        Ok(resolution) if !resolution.linked => LinkedTaskOutput::Silent,
        Ok(resolution) => match resolution.task {
            Some(task) => LinkedTaskOutput::Task(render_task(&task)),
            None => LinkedTaskOutput::Warning(format!(
                "tq reported a linked task for {pr_url} without task details"
            )),
        },
        Err(error) => LinkedTaskOutput::Warning(format!(
            "could not look up the tq task linked to {pr_url}: {error}"
        )),
    }
}

fn render_task(task: &TqGithubResolvedTask) -> String {
    let mut output = format!(
        "tq task #{} [{}]: {}",
        task.number,
        escape_terminal_controls(&task.status),
        escape_terminal_controls(&task.title),
    );
    for line in unchecked_criteria(task.description.as_deref()) {
        output.push('\n');
        output.push_str(&escape_terminal_controls(line));
    }
    output
}

fn escape_terminal_controls(value: &str) -> String {
    value.chars().fold(String::new(), |mut escaped, character| {
        if character.is_control() {
            escaped.extend(character.escape_debug());
        } else {
            escaped.push(character);
        }
        escaped
    })
}

fn unchecked_criteria(description: Option<&str>) -> impl Iterator<Item = &str> {
    description
        .into_iter()
        .flat_map(str::lines)
        .filter(|line| line.trim_start().starts_with("- [ ]"))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const PR_URL: &str = "https://github.com/example/project/pull/17";

    #[rstest]
    #[case::linked_with_unchecked_lines(
        Ok(TqGithubResolve {
            linked: true,
            task: Some(TqGithubResolvedTask {
                number: 42,
                title: "Update sample settings".to_string(),
                status: "in_progress".to_string(),
                description: Some(indoc::indoc! {"
                    - [x] Preserve the default
                    - [ ] Add the new setting
                      - [ ] Document the setting
                    - [ ] Verify the fallback
                "}.to_string()),
            }),
        }),
        LinkedTaskOutput::Task(indoc::indoc! {"
            tq task #42 [in_progress]: Update sample settings
            - [ ] Add the new setting
              - [ ] Document the setting
            - [ ] Verify the fallback
        "}.trim().to_string()),
    )]
    #[case::linked_with_all_lines_checked(
        Ok(TqGithubResolve {
            linked: true,
            task: Some(TqGithubResolvedTask {
                number: 42,
                title: "Update sample settings".to_string(),
                status: "completed".to_string(),
                description: Some("- [x] Preserve the default".to_string()),
            }),
        }),
        LinkedTaskOutput::Task("tq task #42 [completed]: Update sample settings".to_string()),
    )]
    #[case::unlinked(
        Ok(TqGithubResolve {
            linked: false,
            task: None,
        }),
        LinkedTaskOutput::Silent,
    )]
    #[case::null_description(
        Ok(TqGithubResolve {
            linked: true,
            task: Some(TqGithubResolvedTask {
                number: 42,
                title: "Update sample settings".to_string(),
                status: "todo".to_string(),
                description: None,
            }),
        }),
        LinkedTaskOutput::Task("tq task #42 [todo]: Update sample settings".to_string()),
    )]
    #[case::terminal_controls_are_escaped(
        Ok(TqGithubResolve {
            linked: true,
            task: Some(TqGithubResolvedTask {
                number: 42,
                title: "\u{1b}[31mUpdate sample settings\u{1b}[0m".to_string(),
                status: "todo".to_string(),
                description: Some("- [ ] \u{1b}]8;;https://example.invalid\u{7}Details".to_string()),
            }),
        }),
        LinkedTaskOutput::Task(
            "tq task #42 [todo]: \\u{1b}[31mUpdate sample settings\\u{1b}[0m\n- [ ] \\u{1b}]8;;https://example.invalid\\u{7}Details".to_string()
        ),
    )]
    #[case::tq_error(
        Err("tq github resolve failed".to_string()),
        LinkedTaskOutput::Warning(format!(
            "could not look up the tq task linked to {PR_URL}: tq github resolve failed"
        )),
    )]
    fn renders_linked_task_lookup(
        #[case] result: Result<TqGithubResolve, String>,
        #[case] expected: LinkedTaskOutput,
    ) {
        assert_eq!(render_lookup_result(PR_URL, result), expected);
    }
}
