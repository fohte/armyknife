use serde::{Deserialize, Serialize};

use super::Config;
use super::codicons::CODICONS;

/// Display settings for a configured work type.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AgentWorkTypeConfig {
    /// Codicon name of the icon shown in the agent watch marker.
    #[cfg_attr(feature = "schema-gen", schemars(with = "CodiconName"))]
    pub icon: String,

    /// Terminal color used in the agent watch marker.
    pub color: AgentWorkTypeColor,

    /// Name the agent watch command palette also matches when searching sessions of this work type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_label: Option<String>,

    /// Keep this work type as the session role and inject the latest Claude Code skill contents.
    #[serde(default, skip_serializing_if = "is_false")]
    pub persistent: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Display settings for a marker that does not belong to a work type.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AgentWorkTypeMarkerConfig {
    /// Codicon name of the icon shown in the agent watch marker.
    #[cfg_attr(feature = "schema-gen", schemars(with = "CodiconName"))]
    pub icon: String,

    /// Terminal color used in the agent watch marker.
    pub color: AgentWorkTypeColor,
}

/// Nerd Fonts glyph of the Codicon `name`, or `None` when no icon of that name can be drawn.
pub fn codicon_glyph(name: &str) -> Option<char> {
    let index = CODICONS
        .binary_search_by_key(&name, |&(candidate, _)| candidate)
        .ok()?;
    CODICONS.get(index).map(|&(_, glyph)| glyph)
}

#[cfg(feature = "schema-gen")]
struct CodiconName;

#[cfg(feature = "schema-gen")]
impl schemars::JsonSchema for CodiconName {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "CodiconName".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let names: Vec<&str> = CODICONS.iter().map(|&(name, _)| name).collect();
        schemars::json_schema!({
            "description": "A Codicon name that Nerd Fonts also has a glyph for.",
            "type": "string",
            "enum": names,
        })
    }
}

/// Returns icon names that cannot be drawn with the paths of their settings.
pub(crate) fn unknown_codicon_names(config: &Config) -> Vec<(String, String)> {
    let agent = &config.agent;
    let global = agent
        .work_types
        .iter()
        .map(|(name, work_type)| (format!("agent.work_types.{name}.icon"), &work_type.icon));
    let per_repo = config.repos.iter().flat_map(|(repo_id, repo)| {
        repo.agent.work_types.iter().map(move |(name, work_type)| {
            let path = format!("repos.{repo_id}.agent.work_types.{name}.icon");
            (path, &work_type.icon)
        })
    });
    let markers = [
        ("agent.work_type_fallback.icon", &agent.work_type_fallback),
        ("agent.vibe_marker.icon", &agent.vibe_marker),
    ]
    .into_iter()
    .filter_map(|(path, marker)| Some((path.to_string(), &marker.as_ref()?.icon)));

    let mut unknown_icons = global
        .chain(per_repo)
        .chain(markers)
        .filter(|(_, icon)| codicon_glyph(icon).is_none())
        .map(|(path, icon)| (path, icon.clone()))
        .collect::<Vec<_>>();
    unknown_icons.sort_unstable();
    unknown_icons
}

/// A terminal color accepted for an agent watch marker.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum AgentWorkTypeColor {
    Named(AgentWorkTypeNamedColor),
    Rgb([u8; 3]),
    Indexed(u8),
}

/// A named terminal color accepted for an agent watch marker.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentWorkTypeNamedColor {
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
    White,
}

impl From<AgentWorkTypeColor> for ratatui::style::Color {
    fn from(color: AgentWorkTypeColor) -> Self {
        match color {
            AgentWorkTypeColor::Named(color) => color.into(),
            AgentWorkTypeColor::Rgb([red, green, blue]) => Self::Rgb(red, green, blue),
            AgentWorkTypeColor::Indexed(index) => Self::Indexed(index),
        }
    }
}

impl From<AgentWorkTypeNamedColor> for ratatui::style::Color {
    fn from(color: AgentWorkTypeNamedColor) -> Self {
        match color {
            AgentWorkTypeNamedColor::Reset => Self::Reset,
            AgentWorkTypeNamedColor::Black => Self::Black,
            AgentWorkTypeNamedColor::Red => Self::Red,
            AgentWorkTypeNamedColor::Green => Self::Green,
            AgentWorkTypeNamedColor::Yellow => Self::Yellow,
            AgentWorkTypeNamedColor::Blue => Self::Blue,
            AgentWorkTypeNamedColor::Magenta => Self::Magenta,
            AgentWorkTypeNamedColor::Cyan => Self::Cyan,
            AgentWorkTypeNamedColor::Gray => Self::Gray,
            AgentWorkTypeNamedColor::DarkGray => Self::DarkGray,
            AgentWorkTypeNamedColor::LightRed => Self::LightRed,
            AgentWorkTypeNamedColor::LightGreen => Self::LightGreen,
            AgentWorkTypeNamedColor::LightYellow => Self::LightYellow,
            AgentWorkTypeNamedColor::LightBlue => Self::LightBlue,
            AgentWorkTypeNamedColor::LightMagenta => Self::LightMagenta,
            AgentWorkTypeNamedColor::LightCyan => Self::LightCyan,
            AgentWorkTypeNamedColor::White => Self::White,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;
    use rstest::rstest;

    /// Fails when the generated table is not sorted for binary search.
    #[test]
    fn every_codicon_is_found_by_its_name() {
        assert_eq!(
            CODICONS
                .iter()
                .map(|&(name, _)| codicon_glyph(name))
                .collect::<Vec<_>>(),
            CODICONS
                .iter()
                .map(|&(_, glyph)| Some(glyph))
                .collect::<Vec<_>>(),
        );
    }

    #[test]
    fn unknown_codicon_names_omit_drawable_names() {
        let mut config = Config::default();
        let known_name = CODICONS.first().map(|&(name, _)| name.to_owned()).unwrap();
        config.agent.work_types.insert(
            "sample-known".to_owned(),
            AgentWorkTypeConfig {
                icon: known_name,
                color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
                nav_label: None,
                persistent: false,
            },
        );

        assert_eq!(unknown_codicon_names(&config), Vec::new());
    }

    #[rstest]
    #[case::omitted(
        indoc! {"
            icon: '◇'
            color: cyan
        "},
        (None, false)
    )]
    #[case::configured(
        indoc! {"
            icon: '◇'
            color: cyan
            nav_label: Workflows
            persistent: true
        "},
        (Some("Workflows"), true)
    )]
    #[case::nav_label_without_persistence(
        indoc! {"
            icon: '◇'
            color: cyan
            nav_label: Workflows
        "},
        (Some("Workflows"), false)
    )]
    fn work_type_config_deserializes_persistence_with_nav_label(
        #[case] yaml: &str,
        #[case] expected: (Option<&str>, bool),
    ) {
        let actual: AgentWorkTypeConfig = serde_yaml::from_str(yaml).unwrap();
        let (nav_label, persistent) = expected;

        assert_eq!(
            actual,
            AgentWorkTypeConfig {
                icon: "◇".to_owned(),
                color: AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
                nav_label: nav_label.map(str::to_owned),
                persistent,
            },
        );
    }

    #[rstest]
    #[case::reset(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Reset),
        ratatui::style::Color::Reset
    )]
    #[case::black(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Black),
        ratatui::style::Color::Black
    )]
    #[case::red(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Red),
        ratatui::style::Color::Red
    )]
    #[case::green(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Green),
        ratatui::style::Color::Green
    )]
    #[case::yellow(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Yellow),
        ratatui::style::Color::Yellow
    )]
    #[case::blue(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Blue),
        ratatui::style::Color::Blue
    )]
    #[case::magenta(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Magenta),
        ratatui::style::Color::Magenta
    )]
    #[case::cyan(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Cyan),
        ratatui::style::Color::Cyan
    )]
    #[case::gray(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::Gray),
        ratatui::style::Color::Gray
    )]
    #[case::dark_gray(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::DarkGray),
        ratatui::style::Color::DarkGray
    )]
    #[case::light_red(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightRed),
        ratatui::style::Color::LightRed
    )]
    #[case::light_green(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightGreen),
        ratatui::style::Color::LightGreen
    )]
    #[case::light_yellow(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightYellow),
        ratatui::style::Color::LightYellow
    )]
    #[case::light_blue(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightBlue),
        ratatui::style::Color::LightBlue
    )]
    #[case::light_magenta(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightMagenta),
        ratatui::style::Color::LightMagenta
    )]
    #[case::light_cyan(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::LightCyan),
        ratatui::style::Color::LightCyan
    )]
    #[case::white(
        AgentWorkTypeColor::Named(AgentWorkTypeNamedColor::White),
        ratatui::style::Color::White
    )]
    #[case::rgb(AgentWorkTypeColor::Rgb([12, 34, 56]), ratatui::style::Color::Rgb(12, 34, 56))]
    #[case::indexed(AgentWorkTypeColor::Indexed(123), ratatui::style::Color::Indexed(123))]
    fn color_converts_to_ratatui_color(
        #[case] color: AgentWorkTypeColor,
        #[case] expected: ratatui::style::Color,
    ) {
        let actual: ratatui::style::Color = color.into();

        assert_eq!(actual, expected);
    }
}
