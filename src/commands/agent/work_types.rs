use std::collections::HashMap;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

use crate::shared::config::{AgentWorkTypeConfig, Config};

pub(crate) type WorkTypes = HashMap<String, AgentWorkTypeConfig>;

#[derive(Debug, Default)]
pub(crate) struct WorkTypeResolver {
    global_work_types: WorkTypes,
    repository_work_types: HashMap<String, WorkTypes>,
}

impl WorkTypeResolver {
    pub(crate) fn from_config(config: &Config) -> Self {
        Self {
            global_work_types: config.agent.work_types.clone(),
            repository_work_types: config
                .repos
                .iter()
                .filter(|(_, repo)| !repo.agent.work_types.is_empty())
                .map(|(repo_id, repo)| (repo_id.clone(), repo.agent.work_types.clone()))
                .collect(),
        }
    }

    pub(crate) fn from_global_work_types(global_work_types: WorkTypes) -> Self {
        Self {
            global_work_types,
            repository_work_types: HashMap::new(),
        }
    }

    pub(crate) fn has_repository_work_types(&self) -> bool {
        !self.repository_work_types.is_empty()
    }

    pub(crate) fn resolve_for_session(&self, cwd: &Path) -> WorkTypes {
        self.resolve_for_session_with(cwd, super::vibe::repo_identity_for_path)
    }

    fn resolve_for_session_with(
        &self,
        cwd: &Path,
        resolve_repo_identity: impl FnOnce(&Path) -> Option<(String, String)>,
    ) -> WorkTypes {
        if !self.has_repository_work_types() {
            return self.global_work_types.clone();
        }

        let repo_id = resolve_repo_identity(cwd).map(|(owner, repo)| format!("{owner}/{repo}"));
        self.resolve_for_repo(repo_id.as_deref())
    }

    pub(crate) fn resolve_for_repo(&self, repo_id: Option<&str>) -> WorkTypes {
        let mut work_types = self.global_work_types.clone();
        let Some(repo_id) = repo_id else {
            return work_types;
        };

        if let Some((_, repo_work_types)) = self
            .repository_work_types
            .iter()
            .find(|(configured_id, _)| configured_id.eq_ignore_ascii_case(repo_id))
        {
            work_types.extend(repo_work_types.clone());
        }

        work_types
    }

    pub(crate) fn max_icon_width(&self) -> usize {
        self.global_work_types
            .values()
            .chain(
                self.repository_work_types
                    .values()
                    .flat_map(|work_types| work_types.values()),
            )
            .map(|work_type| work_type.icon.width())
            .max()
            .unwrap_or(1)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SessionWorkType<'a> {
    pub session_id: &'a str,
    pub cwd: &'a Path,
    pub work_type: Option<&'a str>,
}

/// Resolves the work types available to a session in `cwd`.
///
/// Repository identity is only needed when at least one repository defines work types.
pub(crate) fn resolve_for_session(config: &Config, cwd: &Path) -> WorkTypes {
    WorkTypeResolver::from_config(config).resolve_for_session(cwd)
}

pub(crate) fn nav_labels_by_session_id<'a>(
    config: &Config,
    sessions: impl IntoIterator<Item = SessionWorkType<'a>>,
    repo_by_id: &HashMap<String, String>,
) -> HashMap<String, Option<String>> {
    let resolver = WorkTypeResolver::from_config(config);
    let mut effective_work_types_by_repo = HashMap::<String, WorkTypes>::new();

    sessions
        .into_iter()
        .filter_map(|session| {
            let work_type = session.work_type?;
            let repo_id = repo_by_id.get(session.session_id).map(String::as_str);
            let cache_key = repo_id
                .map(str::to_owned)
                .unwrap_or_else(|| session.cwd.display().to_string());
            let effective_work_types = effective_work_types_by_repo
                .entry(cache_key)
                .or_insert_with(|| {
                    if repo_id.is_some() {
                        resolver.resolve_for_repo(repo_id)
                    } else {
                        resolver.resolve_for_session(session.cwd)
                    }
                });

            Some((
                session.session_id.to_owned(),
                effective_work_types
                    .get(work_type)
                    .and_then(|config| config.nav_label.clone()),
            ))
        })
        .collect()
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
            persistent: false,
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
        let actual = WorkTypeResolver::from_config(&config()).resolve_for_repo(Some(repo_id));
        let mut expected = HashMap::from([(
            "shared-role".to_owned(),
            AgentWorkTypeConfig {
                icon: expected_shared_icon.to_owned(),
                color: AgentWorkTypeColor::Named(expected_shared_color),
                nav_label: expected_nav_label.map(str::to_owned),
                persistent: false,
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
        let actual = WorkTypeResolver::from_config(&config()).resolve_for_repo(None);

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

        let actual = WorkTypeResolver::from_config(&config).resolve_for_session_with(
            Path::new("/example/path"),
            |_| {
                identity_resolution_attempted.set(true);
                None
            },
        );

        assert_eq!(
            (actual, identity_resolution_attempted.get(),),
            (config.agent.work_types, false),
        );
    }

    #[test]
    fn session_resolution_uses_repository_identity_and_global_fallback() {
        let resolver = WorkTypeResolver::from_config(&config());
        let repository_work_types = resolver
            .resolve_for_session_with(Path::new("/example/path"), |_| {
                Some(("example-org".to_owned(), "example-repo".to_owned()))
            });
        let global_work_types =
            resolver.resolve_for_session_with(Path::new("/example/path"), |_| None);

        assert_eq!(
            (repository_work_types, global_work_types),
            (
                WorkTypeResolver::from_config(&config())
                    .resolve_for_repo(Some("example-org/example-repo")),
                WorkTypeResolver::from_config(&config()).resolve_for_repo(None),
            ),
        );
    }

    #[test]
    fn nav_labels_are_resolved_per_session_repository() {
        let mut config = config();
        if let Some(repo) = config.repos.get_mut("example-org/example-repo")
            && let Some(work_type) = repo.agent.work_types.get_mut("shared-role")
        {
            work_type.nav_label = Some("Repository roles".to_owned());
        }
        let repo_cwd = Path::new("/example/repo");
        let other_cwd = Path::new("/example/other-repo");
        let sessions = [
            SessionWorkType {
                session_id: "repo-session",
                cwd: repo_cwd,
                work_type: Some("shared-role"),
            },
            SessionWorkType {
                session_id: "global-session",
                cwd: other_cwd,
                work_type: Some("shared-role"),
            },
            SessionWorkType {
                session_id: "repo-only-session",
                cwd: other_cwd,
                work_type: Some("repo-role"),
            },
            SessionWorkType {
                session_id: "no-work-type-session",
                cwd: other_cwd,
                work_type: None,
            },
        ];
        let repo_by_id = HashMap::from([
            (
                "repo-session".to_owned(),
                "EXAMPLE-ORG/EXAMPLE-REPO".to_owned(),
            ),
            (
                "global-session".to_owned(),
                "other-org/other-repo".to_owned(),
            ),
            (
                "repo-only-session".to_owned(),
                "other-org/other-repo".to_owned(),
            ),
        ]);

        assert_eq!(
            nav_labels_by_session_id(&config, sessions, &repo_by_id),
            HashMap::from([
                (
                    "repo-session".to_owned(),
                    Some("Repository roles".to_owned()),
                ),
                ("global-session".to_owned(), Some("Global roles".to_owned()),),
                ("repo-only-session".to_owned(), None),
            ]),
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

        assert_eq!(WorkTypeResolver::from_config(&config).max_icon_width(), 2);
    }
}
