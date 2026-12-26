use crate::commands::agent::types::{Session, SessionStatus};
use crate::commands::agent::work_types::{WorkTypes, work_type_display};
use crate::infra::tmux;
use crate::shared::config::{
    AgentWorkTypeColor, AgentWorkTypeMarkerConfig, AgentWorkTypeNamedColor,
};

pub(crate) const TMUX_CC_PANE_STATUS_OPTION: &str = "@armyknife-cc-pane-status";
pub(crate) const TMUX_CC_PANE_WORK_TYPE_OPTION: &str = "@armyknife-cc-pane-work-type";
pub(crate) const TMUX_AGENT_STATUS_KIND_OPTION: &str = "@armyknife-agent-status-kind";

pub(crate) fn tmux_option_commands(
    pane_id: &str,
    session: Option<&Session>,
    work_types: &WorkTypes,
    fallback: Option<&AgentWorkTypeMarkerConfig>,
) -> Vec<Vec<String>> {
    let status = session
        .filter(|session| session.status != SessionStatus::Ended)
        .map(|session| session.display_symbol().to_string());
    let work_type = session
        .and_then(|session| {
            // The pane outlives an ended session, so a fallback would mark a plain shell.
            let fallback = fallback.filter(|_| session.status != SessionStatus::Ended);
            work_type_display(work_types, fallback, session.work_type.as_deref())
        })
        .map(|display| format!("#[fg={}]{}", tmux_color(display.color), display.glyph));
    let agent_status_kind = session
        .filter(|session| session.status != SessionStatus::Ended)
        .and_then(|session| session.agent_status.as_ref())
        .map(|status| status.kind.as_str());

    vec![
        tmux::pane_option_command(pane_id, TMUX_CC_PANE_STATUS_OPTION, status.as_deref()),
        tmux::pane_option_command(pane_id, TMUX_AGENT_STATUS_KIND_OPTION, agent_status_kind),
        tmux::pane_option_command(pane_id, TMUX_CC_PANE_WORK_TYPE_OPTION, work_type.as_deref()),
    ]
}

fn tmux_color(color: AgentWorkTypeColor) -> String {
    match color {
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Reset) => "default".to_string(),
        AgentWorkTypeColor::Named(color) => match palette_index(color) {
            Some(index) => format!("colour{index}"),
            None => "default".to_string(),
        },
        AgentWorkTypeColor::Rgb([red, green, blue]) => format!("#{red:02x}{green:02x}{blue:02x}"),
        AgentWorkTypeColor::Indexed(index) => format!("colour{index}"),
    }
}

fn palette_index(color: AgentWorkTypeNamedColor) -> Option<u8> {
    match color {
        AgentWorkTypeNamedColor::Reset => None,
        AgentWorkTypeNamedColor::Black => Some(0),
        AgentWorkTypeNamedColor::Red => Some(1),
        AgentWorkTypeNamedColor::Green => Some(2),
        AgentWorkTypeNamedColor::Yellow => Some(3),
        AgentWorkTypeNamedColor::Blue => Some(4),
        AgentWorkTypeNamedColor::Magenta => Some(5),
        AgentWorkTypeNamedColor::Cyan => Some(6),
        AgentWorkTypeNamedColor::Gray => Some(7),
        AgentWorkTypeNamedColor::DarkGray => Some(8),
        AgentWorkTypeNamedColor::LightRed => Some(9),
        AgentWorkTypeNamedColor::LightGreen => Some(10),
        AgentWorkTypeNamedColor::LightYellow => Some(11),
        AgentWorkTypeNamedColor::LightBlue => Some(12),
        AgentWorkTypeNamedColor::LightMagenta => Some(13),
        AgentWorkTypeNamedColor::LightCyan => Some(14),
        AgentWorkTypeNamedColor::White => Some(15),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::PathBuf;

    use chrono::Utc;
    use rstest::rstest;

    use super::*;
    use crate::commands::agent::types::{AgentStatus, Engine};
    use crate::shared::config::{AgentWorkTypeColor, AgentWorkTypeConfig};

    fn session(status: SessionStatus, work_type: Option<&str>) -> Session {
        Session {
            launch_id: None,
            archived_at: None,
            pr_context: None,
            created_pr_urls: Vec::new(),
            session_id: "session-test".to_string(),
            crit_urls: Vec::new(),
            crit_not_waiting_urls: Default::default(),
            web_uis: Vec::new(),
            pending_human_review_ids: BTreeSet::new(),
            cwd: PathBuf::from("/tmp/test"),
            transcript_path: None,
            tty: None,
            tmux_info: None,
            status,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            last_prompted_at: None,
            last_message: None,
            current_tool: None,
            current_tool_name: None,
            label: None,
            work_type: work_type.map(str::to_string),
            work_type_pinned: false,
            vibe_enabled: false,
            launched_with_vibe: false,
            child_launch: Default::default(),
            ancestor_session_ids: Vec::new(),
            pending_bg_task_ids: BTreeSet::new(),
            pending_agent_task_ids: BTreeSet::new(),
            pending_permission_agent_ids: BTreeSet::new(),
            status_after_permission: None,
            pending_permission_request_ids: BTreeMap::new(),
            read_at: None,
            sweep_signaled: false,
            stop_blocked_by_armyknife: false,
            prompt_id: None,
            agent_status: None,
            agent_status_clear_pending: false,
            engine: Engine::Claude,
            model: None,
            effort: None,
            persistent_skill: None,
        }
    }

    fn config_with_work_type(color: AgentWorkTypeColor) -> WorkTypes {
        let mut work_types = WorkTypes::default();
        work_types.insert(
            "review".to_string(),
            AgentWorkTypeConfig {
                icon: "code".to_string(),
                color,
                nav_label: None,
                persistent: false,
            },
        );
        work_types
    }

    #[test]
    fn tmux_options_use_session_display_and_configured_work_type() {
        let mut session = session(SessionStatus::Running, Some("review"));
        session.agent_status = Some(AgentStatus {
            kind: "review_pending".to_string(),
            note: "inspect the result".to_string(),
            set_at: None,
            wait: None,
        });

        assert_eq!(
            tmux_option_commands(
                "%42",
                Some(&session),
                &config_with_work_type(AgentWorkTypeColor::Rgb([12, 34, 56])),
                None,
            ),
            vec![
                vec![
                    "set-option",
                    "-p",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-status",
                    "●",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-t",
                    "%42",
                    "@armyknife-agent-status-kind",
                    "review_pending",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-work-type",
                    "#[fg=#0c2238]\u{eac4}",
                ],
            ],
        );
    }

    #[rstest]
    #[case::reset(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Reset), "default")]
    #[case::black(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Black), "colour0")]
    #[case::red(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Red), "colour1")]
    #[case::green(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Green), "colour2")]
    #[case::yellow(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Yellow), "colour3")]
    #[case::blue(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Blue), "colour4")]
    #[case::magenta(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Magenta), "colour5")]
    #[case::cyan(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan), "colour6")]
    #[case::gray(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Gray), "colour7")]
    #[case::dark_gray(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::DarkGray),
        "colour8"
    )]
    #[case::light_red(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightRed),
        "colour9"
    )]
    #[case::light_green(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightGreen),
        "colour10"
    )]
    #[case::light_yellow(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightYellow),
        "colour11"
    )]
    #[case::named(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightBlue),
        "colour12"
    )]
    #[case::light_magenta(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightMagenta),
        "colour13"
    )]
    #[case::light_cyan(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightCyan),
        "colour14"
    )]
    #[case::white(AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::White), "colour15")]
    #[case::rgb(AgentWorkTypeColor::Rgb([12, 34, 56]), "#0c2238")]
    #[case::indexed(AgentWorkTypeColor::Indexed(123), "colour123")]
    fn work_type_colors_use_tmux_syntax(
        #[case] color: AgentWorkTypeColor,
        #[case] expected_color: &str,
    ) {
        let expected_work_type = vec![
            "set-option".to_string(),
            "-p".to_string(),
            "-t".to_string(),
            "%42".to_string(),
            "@armyknife-cc-pane-work-type".to_string(),
            format!("#[fg={expected_color}]\u{eac4}"),
        ];
        assert_eq!(
            tmux_option_commands(
                "%42",
                Some(&session(SessionStatus::Running, Some("review"))),
                &config_with_work_type(color),
                None,
            ),
            vec![
                vec![
                    "set-option".to_string(),
                    "-p".to_string(),
                    "-t".to_string(),
                    "%42".to_string(),
                    "@armyknife-cc-pane-status".to_string(),
                    "●".to_string(),
                ],
                vec![
                    "set-option".to_string(),
                    "-p".to_string(),
                    "-u".to_string(),
                    "-t".to_string(),
                    "%42".to_string(),
                    "@armyknife-agent-status-kind".to_string(),
                ],
                expected_work_type,
            ],
        );
    }

    #[rstest]
    #[case::ended(SessionStatus::Ended, Some("review"))]
    #[case::unknown_work_type(SessionStatus::Stopped, Some("missing"))]
    #[case::no_work_type(SessionStatus::Stopped, None)]
    fn tmux_options_unset_values_without_a_display(
        #[case] status: SessionStatus,
        #[case] work_type: Option<&str>,
    ) {
        let mut session = session(status, work_type);
        if status == SessionStatus::Ended {
            session.agent_status = Some(AgentStatus {
                kind: "handoff_required".to_string(),
                note: "continue elsewhere".to_string(),
                set_at: None,
                wait: None,
            });
        }

        let expected_status = if status == SessionStatus::Ended {
            vec![
                "set-option",
                "-p",
                "-u",
                "-t",
                "%42",
                "@armyknife-cc-pane-status",
            ]
        } else {
            vec![
                "set-option",
                "-p",
                "-t",
                "%42",
                "@armyknife-cc-pane-status",
                "✱",
            ]
        };
        let expected_agent_status_kind = vec![
            "set-option",
            "-p",
            "-u",
            "-t",
            "%42",
            "@armyknife-agent-status-kind",
        ];
        let expected_work_type = if work_type == Some("review") {
            vec![
                "set-option",
                "-p",
                "-t",
                "%42",
                "@armyknife-cc-pane-work-type",
                "#[fg=#0c2238]\u{eac4}",
            ]
        } else {
            vec![
                "set-option",
                "-p",
                "-u",
                "-t",
                "%42",
                "@armyknife-cc-pane-work-type",
            ]
        };
        assert_eq!(
            tmux_option_commands(
                "%42",
                Some(&session),
                &config_with_work_type(AgentWorkTypeColor::Rgb([12, 34, 56])),
                None,
            ),
            vec![
                expected_status,
                expected_agent_status_kind,
                expected_work_type
            ],
        );
    }

    #[rstest]
    #[case::unknown_work_type(Some("missing"))]
    #[case::no_work_type(None)]
    fn tmux_options_show_the_fallback_without_a_configured_work_type(
        #[case] work_type: Option<&str>,
    ) {
        let fallback = AgentWorkTypeMarkerConfig {
            icon: "ellipsis".to_string(),
            color: AgentWorkTypeColor::Rgb([1, 2, 3]),
        };

        assert_eq!(
            tmux_option_commands(
                "%42",
                Some(&session(SessionStatus::Stopped, work_type)),
                &config_with_work_type(AgentWorkTypeColor::Rgb([12, 34, 56])),
                Some(&fallback),
            ),
            vec![
                vec![
                    "set-option",
                    "-p",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-status",
                    "✱",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-agent-status-kind",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-work-type",
                    "#[fg=#010203]\u{ea7c}",
                ],
            ],
        );
    }

    #[rstest]
    #[case::unknown_work_type(Some("missing"))]
    #[case::no_work_type(None)]
    fn tmux_options_leave_the_fallback_off_ended_sessions(#[case] work_type: Option<&str>) {
        let fallback = AgentWorkTypeMarkerConfig {
            icon: "ellipsis".to_string(),
            color: AgentWorkTypeColor::Rgb([1, 2, 3]),
        };

        assert_eq!(
            tmux_option_commands(
                "%42",
                Some(&session(SessionStatus::Ended, work_type)),
                &config_with_work_type(AgentWorkTypeColor::Rgb([12, 34, 56])),
                Some(&fallback),
            ),
            vec![
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-status",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-agent-status-kind",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-work-type",
                ],
            ],
        );
    }

    #[test]
    fn tmux_options_unset_when_session_cannot_be_loaded() {
        assert_eq!(
            tmux_option_commands("%42", None, &WorkTypes::default(), None),
            vec![
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-status",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-agent-status-kind",
                ],
                vec![
                    "set-option",
                    "-p",
                    "-u",
                    "-t",
                    "%42",
                    "@armyknife-cc-pane-work-type",
                ],
            ],
        );
    }
}
