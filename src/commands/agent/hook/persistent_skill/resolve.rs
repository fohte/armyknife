use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ResolvedSkill {
    pub path: PathBuf,
    pub contents: String,
}

pub(super) fn resolve_skill(
    cwd: &Path,
    skill_name: &str,
    config_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Result<ResolvedSkill> {
    let mut candidates = Vec::new();
    let personal_config_dir = config_dir
        .map(Path::to_path_buf)
        .or_else(|| home_dir.map(|home| home.join(".claude")));
    if let Some(config_dir) = personal_config_dir {
        candidates.push(config_dir.join("skills").join(skill_name).join("SKILL.md"));
    }

    let roots = project_roots(cwd).unwrap_or_default();
    for root in &roots {
        candidates.push(
            root.join(".claude")
                .join("skills")
                .join(skill_name)
                .join("SKILL.md"),
        );
    }

    if let Some(worktree_root) = roots.first()
        && !worktree_root.join(".claude/skills").is_dir()
        && let Some(main_root) = main_checkout_root(worktree_root)
    {
        candidates.push(
            main_root
                .join(".claude")
                .join("skills")
                .join(skill_name)
                .join("SKILL.md"),
        );
    }

    let searched = candidates
        .iter()
        .map(|path| format!("  - {}", path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    if !is_supported_name(skill_name) {
        bail!(
            "unsupported skill name `{skill_name}`; only unqualified skill names are supported; searched paths:\n{searched}"
        );
    }

    for candidate in candidates {
        match fs::read(&candidate) {
            Ok(bytes) => {
                let contents = String::from_utf8(bytes).with_context(|| {
                    format!("skill file is not valid UTF-8: {}", candidate.display())
                })?;
                return Ok(ResolvedSkill {
                    path: candidate,
                    contents,
                });
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not read persistent skill; searched paths:\n{searched}")
                });
            }
        }
    }

    bail!("persistent skill `{skill_name}` was not found; searched paths:\n{searched}")
}

fn is_supported_name(skill_name: &str) -> bool {
    !skill_name.is_empty()
        && skill_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn project_roots(cwd: &Path) -> Result<Vec<PathBuf>> {
    let worktree_root = cwd
        .ancestors()
        .find(|path| path.join(".git").exists())
        .context("could not find the worktree root from the session cwd")?;
    Ok(cwd
        .ancestors()
        .take_while(|path| path.starts_with(worktree_root))
        .map(Path::to_path_buf)
        .collect())
}

fn main_checkout_root(worktree_root: &Path) -> Option<PathBuf> {
    let dot_git = worktree_root.join(".git");
    if dot_git.is_dir() {
        return None;
    }
    let contents = fs::read_to_string(dot_git).ok()?;
    let git_dir = contents.strip_prefix("gitdir:")?.trim();
    let git_dir = PathBuf::from(git_dir);
    let git_dir = if git_dir.is_absolute() {
        git_dir
    } else {
        worktree_root.join(git_dir)
    };
    git_dir.parent()?.parent()?.parent().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::{fixture, rstest};
    use std::fs;
    use tempfile::TempDir;

    fn write_skill(root: &Path, name: &str, body: &str) -> PathBuf {
        let path = root.join("skills").join(name).join("SKILL.md");
        fs::create_dir_all(path.parent().expect("skill path should have a parent"))
            .expect("skill directory should be created");
        fs::write(&path, body).expect("skill should be written");
        path
    }

    #[fixture]
    fn skill_priority_fixture() -> TempDir {
        let root = TempDir::new().expect("fixture root should be created");
        let personal_repo = root.path().join("personal/repo");
        fs::create_dir_all(&personal_repo).expect("personal repository should be created");
        fs::write(personal_repo.join(".git"), "").expect("git marker should be written");
        write_skill(&personal_repo.join(".claude"), "sample-role", "project");
        write_skill(
            &root.path().join("personal-config"),
            "sample-role",
            "personal",
        );

        let nearest_repo = root.path().join("nearest/repo");
        fs::create_dir_all(&nearest_repo).expect("nearest repository should be created");
        fs::write(nearest_repo.join(".git"), "").expect("git marker should be written");
        write_skill(&nearest_repo.join(".claude"), "sample-role", "parent");
        let nearest_cwd = nearest_repo.join("packages/example");
        fs::create_dir_all(&nearest_cwd).expect("nested cwd should be created");
        write_skill(&nearest_cwd.join(".claude"), "sample-role", "nearest");
        fs::create_dir_all(root.path().join("empty-config"))
            .expect("empty config directory should be created");

        root
    }

    #[rstest]
    #[case::personal_before_project(
        "personal/repo",
        "personal-config",
        "personal-config/skills/sample-role/SKILL.md",
        "personal"
    )]
    #[case::nearest_project_before_parent(
        "nearest/repo/packages/example",
        "empty-config",
        "nearest/repo/packages/example/.claude/skills/sample-role/SKILL.md",
        "nearest"
    )]
    fn resolves_the_highest_priority_skill(
        skill_priority_fixture: TempDir,
        #[case] cwd: &str,
        #[case] config_dir: &str,
        #[case] expected_path: &str,
        #[case] expected_contents: &str,
    ) {
        let root = skill_priority_fixture.path();
        let actual = resolve_skill(
            &root.join(cwd),
            "sample-role",
            Some(&root.join(config_dir)),
            None,
        )
        .expect("highest priority skill should resolve");

        assert_eq!(
            actual,
            ResolvedSkill {
                path: root.join(expected_path),
                contents: expected_contents.to_owned(),
            }
        );
    }

    #[test]
    fn reports_search_paths_for_an_unsupported_qualified_skill() {
        let root = TempDir::new().expect("repository should be created");
        fs::write(root.path().join(".git"), "").expect("git marker should be written");

        let config = TempDir::new().expect("config directory should be created");
        let actual = resolve_skill(
            root.path(),
            "extension:sample-role",
            Some(config.path()),
            None,
        )
        .expect_err("qualified skills should be unsupported")
        .to_string();

        assert_eq!(
            actual,
            format!(
                "unsupported skill name `extension:sample-role`; only unqualified skill names are supported; searched paths:\n  - {}/skills/extension:sample-role/SKILL.md\n  - {}/.claude/skills/extension:sample-role/SKILL.md",
                config.path().display(),
                root.path().display(),
            ),
        );
    }

    #[test]
    fn resolves_personal_skill_without_a_git_worktree() {
        let cwd = TempDir::new().expect("cwd should be created");
        let config = TempDir::new().expect("config directory should be created");
        let expected_path = write_skill(config.path(), "sample-role", "personal");

        let actual = resolve_skill(cwd.path(), "sample-role", Some(config.path()), None)
            .expect("personal skill should resolve outside a worktree");

        assert_eq!(
            actual,
            ResolvedSkill {
                path: expected_path,
                contents: "personal".to_owned(),
            },
        );
    }

    #[test]
    fn resolves_main_checkout_skill_from_a_linked_worktree() {
        let fixture_root = TempDir::new().expect("fixture root should be created");
        let main_checkout = fixture_root.path().join("main-checkout");
        let worktree = fixture_root.path().join("linked-worktree");
        let worktree_git_dir = main_checkout.join(".git/worktrees/linked-worktree");
        fs::create_dir_all(&worktree_git_dir).expect("worktree git directory should be created");
        fs::create_dir_all(&worktree).expect("linked worktree should be created");
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}", worktree_git_dir.display()),
        )
        .expect("worktree git pointer should be written");
        let expected_path = write_skill(
            &main_checkout.join(".claude"),
            "sample-role",
            "main checkout skill",
        );

        let actual = resolve_skill(&worktree, "sample-role", None, None)
            .expect("main checkout skill should resolve");

        assert_eq!(
            actual,
            ResolvedSkill {
                path: expected_path,
                contents: "main checkout skill".to_owned(),
            },
        );
    }
}
