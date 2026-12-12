use std::path::Path;

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

pub(super) fn version(contents: &str, skill_path: &Path) -> String {
    let base_directory = base_directory(skill_path);
    let mut hasher = Sha256::new();
    hasher.update(contents.as_bytes());
    hasher.update([0]);
    hasher.update(base_directory.as_bytes());
    crate::shared::hex::encode(hasher.finalize())
}

pub(super) fn render_parts(
    skill_name: &str,
    version: &str,
    skill_path: &Path,
    session_id: &str,
    contents: &str,
    budget: usize,
) -> Result<Vec<String>> {
    let base_directory = base_directory(skill_path);
    let version_prefix = &version[..version.len().min(12)];
    let body = substitute_placeholders(&without_frontmatter(contents), &base_directory, session_id);

    let mut expected_parts = 1;
    for _ in 0..16 {
        let chunks = split_body(
            &body,
            skill_name,
            version_prefix,
            &base_directory,
            budget,
            expected_parts,
        )?;
        if chunks.len() == expected_parts {
            return Ok(chunks
                .into_iter()
                .enumerate()
                .map(|(index, chunk)| {
                    format!(
                        "{}{}",
                        header(
                            skill_name,
                            version_prefix,
                            &base_directory,
                            part_label(expected_parts, index),
                        ),
                        chunk
                    )
                })
                .collect());
        }
        expected_parts = chunks.len();
    }
    bail!("could not split persistent skill into stable numbered parts")
}

fn part_label(total: usize, index: usize) -> Option<(usize, usize)> {
    (total > 1).then_some((index + 1, total))
}

fn base_directory(skill_path: &Path) -> String {
    skill_path
        .parent()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn header(
    skill_name: &str,
    version_prefix: &str,
    base_directory: &str,
    part: Option<(usize, usize)>,
) -> String {
    let part = part
        .map(|(number, total)| format!(" Part {number} of {total}."))
        .unwrap_or_default();
    indoc::formatdoc! {"
        Persistent role skill `{skill_name}` (sha256 {version_prefix}). This is the current SKILL.md defining the session's ongoing role. It supersedes every earlier copy of this skill in the conversation, including copies re-attached after compaction. Using other skills temporarily or delegating to subagents does not end this role.{part}
        Base directory for this skill: {base_directory}

    "}
}

fn split_body(
    body: &str,
    skill_name: &str,
    version_prefix: &str,
    base_directory: &str,
    budget: usize,
    expected_parts: usize,
) -> Result<Vec<String>> {
    if body.is_empty() {
        let prefix = header(
            skill_name,
            version_prefix,
            base_directory,
            (expected_parts > 1).then_some((1, expected_parts)),
        );
        if utf16_len(&prefix) > budget {
            bail!("persistent skill header exceeds the hook context limit");
        }
        return Ok(vec![String::new()]);
    }

    let mut remaining = body;
    let mut chunks = Vec::new();
    while !remaining.is_empty() {
        let part_number = chunks.len() + 1;
        let prefix = header(
            skill_name,
            version_prefix,
            base_directory,
            (expected_parts > 1).then_some((part_number, expected_parts)),
        );
        let capacity = budget.saturating_sub(utf16_len(&prefix));
        if capacity == 0 {
            bail!("persistent skill header exceeds the hook context limit");
        }
        let end = body_prefix_boundary(remaining, capacity).ok_or_else(|| {
            anyhow::anyhow!("persistent skill cannot fit in the hook context limit")
        })?;
        chunks.push(remaining[..end].to_owned());
        remaining = &remaining[end..];
    }
    Ok(chunks)
}

fn body_prefix_boundary(body: &str, capacity: usize) -> Option<usize> {
    let mut end = 0;
    let mut last_line_end = None;
    let mut used = 0;
    for (index, character) in body.char_indices() {
        let units = character.len_utf16();
        if used + units > capacity {
            break;
        }
        used += units;
        end = index + character.len_utf8();
        if character == '\n' {
            last_line_end = Some(end);
        }
    }
    if end == body.len() {
        return Some(end);
    }
    last_line_end.filter(|line_end| *line_end > 0)
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn without_frontmatter(contents: &str) -> String {
    let mut lines = contents.split_inclusive('\n');
    if lines
        .next()
        .is_none_or(|line| line.trim_end_matches(['\r', '\n']) != "---")
    {
        return contents.to_owned();
    }

    let mut offset = contents
        .find('\n')
        .map_or(contents.len(), |index| index + 1);
    for line in lines {
        let next_offset = offset + line.len();
        if line.trim_end_matches(['\r', '\n']) == "---" {
            return contents[next_offset..].to_owned();
        }
        offset = next_offset;
    }
    contents.to_owned()
}

fn substitute_placeholders(body: &str, skill_directory: &str, session_id: &str) -> String {
    body.replace("${CLAUDE_SKILL_DIR}", skill_directory)
        .replace("${CLAUDE_SESSION_ID}", session_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    #[test]
    fn version_changes_when_the_skill_directory_changes() {
        let contents = "Keep the sample role active.\n";
        let first = version(contents, Path::new("/fixture/first/SKILL.md"));
        let second = version(contents, Path::new("/fixture/second/SKILL.md"));

        assert_eq!(first == second, false);
    }

    #[test]
    fn removes_frontmatter_and_expands_only_supported_placeholders() {
        let contents = indoc! {"
            ---
            name: sample-role
            description: Example.
            ---
            Skill directory: ${CLAUDE_SKILL_DIR}
            Session: ${CLAUDE_SESSION_ID}
            Other: ${OTHER_VALUE}
            !`run command`
        "};

        let actual = render_parts(
            "sample-role",
            "abcdef0123456789",
            Path::new("/workspace/.claude/skills/sample-role/SKILL.md"),
            "session-fixture",
            contents,
            9_500,
        )
        .expect("skill should render");

        assert_eq!(
            (actual.len(), actual.first().cloned()),
            (
                1,
                Some(indoc! {"
                    Persistent role skill `sample-role` (sha256 abcdef012345). This is the current SKILL.md defining the session's ongoing role. It supersedes every earlier copy of this skill in the conversation, including copies re-attached after compaction. Using other skills temporarily or delegating to subagents does not end this role.
                    Base directory for this skill: /workspace/.claude/skills/sample-role

                    Skill directory: /workspace/.claude/skills/sample-role
                    Session: session-fixture
                    Other: ${OTHER_VALUE}
                    !`run command`
                "}
                .to_owned()),
            ),
        );
    }

    #[test]
    fn splits_large_skills_into_numbered_parts_within_utf16_budget() {
        let contents = format!("{}🧭\n{}", "line one\n".repeat(700), "last line");
        let budget = 700;
        let parts = render_parts(
            "sample-role",
            "0123456789abcdef",
            Path::new("/workspace/skills/sample-role/SKILL.md"),
            "session-fixture",
            &contents,
            budget,
        )
        .expect("large skill should be split");

        let reconstructed_body = parts
            .iter()
            .enumerate()
            .map(|(index, part)| {
                part.strip_prefix(&header(
                    "sample-role",
                    "0123456789ab",
                    "/workspace/skills/sample-role",
                    Some((index + 1, parts.len())),
                ))
            })
            .collect::<Option<Vec<_>>>()
            .map(|chunks| chunks.concat());
        assert_eq!(
            (
                parts.len() > 1,
                parts
                    .iter()
                    .map(|part| utf16_len(part) <= budget)
                    .collect::<Vec<_>>(),
                reconstructed_body,
            ),
            (true, vec![true; parts.len()], Some(contents)),
        );
    }

    #[test]
    fn rejects_a_line_that_cannot_fit_without_splitting_it() {
        let contents = format!("{}\n", "x".repeat(1_000));
        let actual = render_parts(
            "sample-role",
            "0123456789abcdef",
            Path::new("/workspace/skills/sample-role/SKILL.md"),
            "session-fixture",
            &contents,
            700,
        )
        .map_err(|error| error.to_string());

        assert_eq!(
            actual,
            Err("persistent skill cannot fit in the hook context limit".to_owned()),
        );
    }
}
