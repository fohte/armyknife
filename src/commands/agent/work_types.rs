use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;

use crate::shared::config::{
    AgentConfig, AgentWorkTypeColor, AgentWorkTypeConfig, AgentWorkTypeMarkerConfig, Config,
    RepoConfig, codicon_glyph,
};

pub(crate) type WorkTypes = HashMap<String, AgentWorkTypeConfig>;

/// A marker that can be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MarkerDisplay<'a> {
    /// Codicon name.
    pub icon: &'a str,
    /// Nerd Fonts glyph of `icon`.
    pub glyph: char,
    pub color: AgentWorkTypeColor,
}

/// `None` when no icon called `icon` can be drawn.
pub(crate) fn marker_display(icon: &str, color: AgentWorkTypeColor) -> Option<MarkerDisplay<'_>> {
    codicon_glyph(icon).map(|glyph| MarkerDisplay { icon, glyph, color })
}

/// The marker of a session's work type, or `fallback` when the session has no work type, the
/// work type is not configured, or its icon cannot be drawn.
pub(crate) fn work_type_display<'a>(
    work_types: &'a WorkTypes,
    fallback: Option<&'a AgentWorkTypeMarkerConfig>,
    work_type: Option<&str>,
) -> Option<MarkerDisplay<'a>> {
    work_type
        .and_then(|work_type| work_types.get(work_type))
        .and_then(|config| marker_display(&config.icon, config.color))
        .or_else(|| fallback.and_then(|marker| marker_display(&marker.icon, marker.color)))
}

/// A work type marker as watch-web draws it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WorkTypeDisplayView {
    pub icon: String,
    /// `#rrggbb` for an RGB color. Terminal palette colors have no fixed value outside the
    /// terminal, so they are `None`.
    pub color: Option<String>,
}

impl From<MarkerDisplay<'_>> for WorkTypeDisplayView {
    fn from(display: MarkerDisplay<'_>) -> Self {
        Self {
            icon: display.icon.to_owned(),
            color: match display.color {
                AgentWorkTypeColor::Rgb([red, green, blue]) => {
                    Some(format!("#{red:02x}{green:02x}{blue:02x}"))
                }
                AgentWorkTypeColor::Named(_) | AgentWorkTypeColor::Indexed(_) => None,
            },
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct WorkTypeResolver {
    global_work_types: WorkTypes,
    repository_work_types: HashMap<String, WorkTypes>,
}

impl WorkTypeResolver {
    pub(crate) fn from_config(config: &Config) -> Self {
        Self::from_parts(&config.agent, &config.repos)
    }

    fn from_parts(agent: &AgentConfig, repos: &HashMap<String, RepoConfig>) -> Self {
        Self {
            global_work_types: agent.work_types.clone(),
            repository_work_types: repos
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

/// Work type fields of one session in watch-web.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionWorkTypeView {
    pub nav_label: Option<String>,
    pub display: Option<WorkTypeDisplayView>,
}

pub(crate) fn work_type_views_by_session_id<'a>(
    agent: &AgentConfig,
    repos: &HashMap<String, RepoConfig>,
    sessions: impl IntoIterator<Item = SessionWorkType<'a>>,
    repo_by_id: &HashMap<String, String>,
) -> HashMap<String, SessionWorkTypeView> {
    let resolver = WorkTypeResolver::from_parts(agent, repos);
    let mut effective_work_types_by_repo = HashMap::<String, WorkTypes>::new();
    let no_work_types = WorkTypes::default();
    let fallback = agent.work_type_fallback.as_ref();

    sessions
        .into_iter()
        .map(|session| {
            // Sessions without a work type need no repository lookup.
            let work_types = match session.work_type {
                Some(_) => {
                    let repo_id = repo_by_id.get(session.session_id).map(String::as_str);
                    let cache_key = repo_id
                        .map(str::to_owned)
                        .unwrap_or_else(|| session.cwd.display().to_string());
                    &*effective_work_types_by_repo
                        .entry(cache_key)
                        .or_insert_with(|| {
                            if repo_id.is_some() {
                                resolver.resolve_for_repo(repo_id)
                            } else {
                                resolver.resolve_for_session(session.cwd)
                            }
                        })
                }
                None => &no_work_types,
            };
            let view = SessionWorkTypeView {
                nav_label: session
                    .work_type
                    .and_then(|work_type| work_types.get(work_type)?.nav_label.clone()),
                display: work_type_display(work_types, fallback, session.work_type)
                    .map(WorkTypeDisplayView::from),
            };
            (session.session_id.to_owned(), view)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use rstest::rstest;

    use super::*;
    use crate::shared::config::{AgentWorkTypeNamedColor, RepoAgentConfig, RepoConfig};

    const CYAN: AgentWorkTypeColor = AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan);
    const FALLBACK_COLOR: AgentWorkTypeColor = AgentWorkTypeColor::Rgb([1, 2, 3]);

    fn work_type(icon: &str, color: AgentWorkTypeNamedColor) -> AgentWorkTypeConfig {
        AgentWorkTypeConfig {
            icon: icon.to_owned(),
            color: AgentWorkTypeColor::Named(color),
            nav_label: None,
            persistent: false,
        }
    }

    fn config() -> Config {
        let mut shared_work_type = work_type("code", AgentWorkTypeNamedColor::Cyan);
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
                                work_type("search", AgentWorkTypeNamedColor::Red),
                            ),
                            (
                                "repo-role".to_owned(),
                                work_type("bug", AgentWorkTypeNamedColor::Green),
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
        "code",
        AgentWorkTypeNamedColor::Cyan,
        false,
        Some("Global roles")
    )]
    #[case::repo_override(
        "example-org/example-repo",
        "search",
        AgentWorkTypeNamedColor::Red,
        true,
        None
    )]
    #[case::case_insensitive(
        "EXAMPLE-ORG/EXAMPLE-REPO",
        "search",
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
                work_type("bug", AgentWorkTypeNamedColor::Green),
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
                    ..work_type("code", AgentWorkTypeNamedColor::Cyan)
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
    fn work_type_views_are_resolved_per_session_repository() {
        let mut config = config();
        config.agent.work_type_fallback = Some(AgentWorkTypeMarkerConfig {
            icon: "ellipsis".to_owned(),
            color: FALLBACK_COLOR,
        });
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

        let view = |nav_label: Option<&str>, icon: &str, color: Option<&str>| SessionWorkTypeView {
            nav_label: nav_label.map(str::to_owned),
            display: Some(WorkTypeDisplayView {
                icon: icon.to_owned(),
                color: color.map(str::to_owned),
            }),
        };
        assert_eq!(
            work_type_views_by_session_id(&config.agent, &config.repos, sessions, &repo_by_id),
            HashMap::from([
                (
                    "repo-session".to_owned(),
                    view(Some("Repository roles"), "search", None),
                ),
                (
                    "global-session".to_owned(),
                    view(Some("Global roles"), "code", None),
                ),
                (
                    "repo-only-session".to_owned(),
                    view(None, "ellipsis", Some("#010203")),
                ),
                (
                    "no-work-type-session".to_owned(),
                    view(None, "ellipsis", Some("#010203")),
                ),
            ]),
        );
    }

    #[rstest]
    #[case::configured(Some("shared-role"), Some("ellipsis"), Some(("code", '\u{eac4}', CYAN)))]
    #[case::no_work_type(None, Some("ellipsis"), Some(("ellipsis", '\u{ea7c}', FALLBACK_COLOR)))]
    #[case::unconfigured(
        Some("missing-role"),
        Some("ellipsis"),
        Some(("ellipsis", '\u{ea7c}', FALLBACK_COLOR))
    )]
    #[case::unknown_icon(
        Some("broken-role"),
        Some("ellipsis"),
        Some(("ellipsis", '\u{ea7c}', FALLBACK_COLOR))
    )]
    #[case::no_fallback(Some("missing-role"), None, None)]
    #[case::unknown_fallback_icon(None, Some("no-such-icon"), None)]
    fn work_types_that_cannot_be_drawn_use_the_fallback(
        #[case] work_type_name: Option<&str>,
        #[case] fallback_icon: Option<&str>,
        #[case] expected: Option<(&str, char, AgentWorkTypeColor)>,
    ) {
        let work_types = HashMap::from([
            (
                "shared-role".to_owned(),
                work_type("code", AgentWorkTypeNamedColor::Cyan),
            ),
            (
                "broken-role".to_owned(),
                work_type("no-such-icon", AgentWorkTypeNamedColor::Red),
            ),
        ]);
        let fallback = fallback_icon.map(|icon| AgentWorkTypeMarkerConfig {
            icon: icon.to_owned(),
            color: FALLBACK_COLOR,
        });

        let actual = work_type_display(&work_types, fallback.as_ref(), work_type_name)
            .map(|display| (display.icon, display.glyph, display.color));

        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::rgb(AgentWorkTypeColor::Rgb([12, 34, 56]), Some("#0c2238"))]
    #[case::named(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Red), None)]
    #[case::indexed(AgentWorkTypeColor::Indexed(123), None)]
    fn only_rgb_colors_reach_watch_web(
        #[case] color: AgentWorkTypeColor,
        #[case] expected: Option<&str>,
    ) {
        let display = MarkerDisplay {
            icon: "code",
            glyph: '\u{eac4}',
            color,
        };

        assert_eq!(
            WorkTypeDisplayView::from(display),
            WorkTypeDisplayView {
                icon: "code".to_owned(),
                color: expected.map(str::to_owned),
            },
        );
    }
}
