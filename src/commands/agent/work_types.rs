use std::collections::HashMap;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

use crate::shared::config::{AgentWorkTypeConfig, Config};

pub(crate) type WorkTypes = HashMap<String, AgentWorkTypeConfig>;

/// Resolves the work types available to a session in `cwd`.
///
/// Repository identity is only needed when at least one repository defines work types.
pub(crate) fn resolve_for_session(config: &Config, cwd: &Path) -> WorkTypes {
    resolve_for_session_with(config, cwd, super::vibe::repo_identity_for_path)
}

fn resolve_for_session_with(
    config: &Config,
    cwd: &Path,
    resolve_repo_identity: impl FnOnce(&Path) -> Option<(String, String)>,
) -> WorkTypes {
    if !config
        .repos
        .values()
        .any(|repo| !repo.agent.work_types.is_empty())
    {
        return config.agent.work_types.clone();
    }

    let repo_id = resolve_repo_identity(cwd).map(|(owner, repo)| format!("{owner}/{repo}"));
    resolve_for_repo(config, repo_id.as_deref())
}

pub(crate) fn resolve_for_repo(config: &Config, repo_id: Option<&str>) -> WorkTypes {
    let mut work_types = config.agent.work_types.clone();
    let Some(repo_id) = repo_id else {
        return work_types;
    };

    if let Some((_, repo_config)) = config
        .repos
        .iter()
        .find(|(configured_id, _)| configured_id.eq_ignore_ascii_case(repo_id))
    {
        work_types.extend(repo_config.agent.work_types.clone());
    }

    work_types
}

pub(crate) fn max_icon_width(config: &Config) -> usize {
    config
        .agent
        .work_types
        .values()
        .chain(
            config
                .repos
                .values()
                .flat_map(|repo| repo.agent.work_types.values()),
        )
        .map(|work_type| work_type.icon.width())
        .max()
        .unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::rstest;

    use super::*;
    use crate::shared::config::{
        AgentWorkTypeColor, AgentWorkTypeNamedColor, RepoAgentConfig, RepoConfig,
    };

    fn work_type(icon: &str, color: AgentWorkTypeNamedColor) -> AgentWorkTypeConfig {
        AgentWorkTypeConfig {
            icon: icon.to_owned(),
            color: AgentWorkTypeColor::Named(color),
            nav_label: None,
        }
    }

    fn config() -> Config {
        let mut shared_work_type = work_type("◇", AgentWorkTypeNamedColor::Cyan);
        shared_work_type.nav_label = Some("Global roles".to_owned());
        Config {
            agent: crate::shared::config::AgentConfig {
                work_types: HashMap::from([("shared-role".to_owned(), shared_work_type)]),
                ..Default::default()
            },
            repos: HashMap::from([(
                "example-org/example-repo".to_owned(),
                RepoConfig {
                    agent: RepoAgentConfig {
                        work_types: HashMap::from([
                            (
                                "shared-role".to_owned(),
                                work_type("◆", AgentWorkTypeNamedColor::Red),
                            ),
                            (
                                "repo-role".to_owned(),
                                work_type("○", AgentWorkTypeNamedColor::Green),
                            ),
                        ]),
                    },
                    ..Default::default()
                },
            )]),
            ..Default::default()
        }
    }

    #[rstest]
    #[case::global_only(
        "unknown-org/unknown-repo",
        "◇",
        AgentWorkTypeNamedColor::Cyan,
        false,
        Some("Global roles")
    )]
    #[case::repo_override(
        "example-org/example-repo",
        "◆",
        AgentWorkTypeNamedColor::Red,
        true,
        None
    )]
    #[case::case_insensitive(
        "EXAMPLE-ORG/EXAMPLE-REPO",
        "◆",
        AgentWorkTypeNamedColor::Red,
        true,
        None
    )]
    fn repository_work_types_resolve_with_global_fallback(
        #[case] repo_id: &str,
        #[case] expected_shared_icon: &str,
        #[case] expected_shared_color: AgentWorkTypeNamedColor,
        #[case] includes_repo_role: bool,
        #[case] expected_nav_label: Option<&str>,
    ) {
        let actual = resolve_for_repo(&config(), Some(repo_id));
        let mut expected = HashMap::from([(
            "shared-role".to_owned(),
            AgentWorkTypeConfig {
                icon: expected_shared_icon.to_owned(),
                color: AgentWorkTypeColor::Named(expected_shared_color),
                nav_label: expected_nav_label.map(str::to_owned),
            },
        )]);
        if includes_repo_role {
            expected.insert(
                "repo-role".to_owned(),
                work_type("○", AgentWorkTypeNamedColor::Green),
            );
        }

        assert_eq!(actual, expected);
    }

    #[test]
    fn no_repository_identity_exposes_only_global_work_types() {
        let actual = resolve_for_repo(&config(), None);

        assert_eq!(
            actual,
            HashMap::from([(
                "shared-role".to_owned(),
                AgentWorkTypeConfig {
                    nav_label: Some("Global roles".to_owned()),
                    ..work_type("◇", AgentWorkTypeNamedColor::Cyan)
                },
            )]),
        );
    }

    #[test]
    fn global_only_config_does_not_resolve_repository_identity() {
        let mut config = config();
        config.repos = HashMap::from([(
            "example-org/example-repo".to_owned(),
            RepoConfig {
                direct_commit: true,
                ..Default::default()
            },
        )]);
        let identity_resolution_attempted = std::cell::Cell::new(false);

        let actual = resolve_for_session_with(&config, Path::new("/example/path"), |_| {
            identity_resolution_attempted.set(true);
            None
        });

        assert_eq!(
            (actual, identity_resolution_attempted.get(),),
            (config.agent.work_types, false),
        );
    }

    #[test]
    fn max_icon_width_includes_repository_work_types() {
        let mut config = config();
        if let Some(repo) = config.repos.get_mut("example-org/example-repo") {
            repo.agent.work_types.insert(
                "wide-role".to_owned(),
                work_type("界", AgentWorkTypeNamedColor::Blue),
            );
        }

        assert_eq!(max_icon_width(&config), 2);
    }
}
