use serde::{Deserialize, Serialize};

/// Display settings for a configured work type.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct AgentWorkTypeConfig {
    /// Icon shown in the agent watch marker.
    pub icon: String,

    /// Terminal color used in the agent watch marker.
    pub color: AgentWorkTypeColor,

    /// Heading used for this work type's session list in the agent watch navigation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav_label: Option<String>,

    /// Keep this work type as the session role and inject the latest Claude Code skill contents.
    #[serde(default, skip_serializing_if = "is_false")]
    pub persistent: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Display settings for an agent watch marker without a named work type.
#[cfg_attr(feature = "schema-gen", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema-gen", schemars(extend("additionalProperties" = false)))]
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AgentWorkTypeMarkerConfig {
    /// Icon shown in the agent watch marker.
    pub icon: String,

    /// Terminal color used in the agent watch marker.
    pub color: AgentWorkTypeColor,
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
