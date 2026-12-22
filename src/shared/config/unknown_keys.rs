use super::work_type::log_unknown_icon_names;
use super::{Config, LayoutNode};

pub(super) fn deserialize_config_value(
    value: serde_yaml::Value,
) -> Result<(Config, Vec<String>), serde_yaml::Error> {
    let mut unknown_paths = collect_untagged_layout_unknown_paths(&value);
    let result = serde_ignored::deserialize(value, |path| unknown_paths.push(path.to_string()));
    unknown_paths.sort_unstable();
    unknown_paths.dedup();
    result.map(|mut config: Config| {
        config.agent.apply_profile_overrides(chrono::Utc::now());
        log_unknown_icon_names(&config);
        (config, unknown_paths)
    })
}

pub(super) fn deserialize_config_without_warnings(
    value: Option<serde_yaml::Value>,
) -> anyhow::Result<Config> {
    let Some(value) = value else {
        return Ok(Config::default());
    };

    serde_yaml::from_value::<Config>(value).map_err(Into::into)
}

pub(super) fn log_unknown_config_keys(unknown_paths: &[String]) {
    if !unknown_paths.is_empty() {
        tracing::warn!(
            unknown_key_paths = %unknown_paths.join(", "),
            "Ignoring unknown configuration keys"
        );
    }
}

pub(super) fn collect_untagged_layout_unknown_paths(value: &serde_yaml::Value) -> Vec<String> {
    let Some(layout) = mapping_value(value, "agent")
        .and_then(|agent| mapping_value(agent, "worktree"))
        .and_then(|worktree| mapping_value(worktree, "layout"))
    else {
        return Vec::new();
    };

    let Ok(layout_node) = serde_yaml::from_value::<LayoutNode>(layout.clone()) else {
        return Vec::new();
    };

    let mut unknown_paths = Vec::new();
    collect_layout_unknown_paths(
        layout,
        &layout_node,
        "agent.worktree.layout",
        &mut unknown_paths,
    );
    unknown_paths
}

fn mapping_value<'a>(value: &'a serde_yaml::Value, key: &str) -> Option<&'a serde_yaml::Value> {
    value
        .as_mapping()?
        .get(serde_yaml::Value::String(key.to_string()))
}

fn collect_layout_unknown_paths(
    value: &serde_yaml::Value,
    node: &LayoutNode,
    path: &str,
    unknown_paths: &mut Vec<String>,
) {
    // Untagged deserialization buffers these objects before trying split and pane variants.
    let Some(mapping) = value.as_mapping() else {
        return;
    };
    let known_keys: &[&str] = match node {
        LayoutNode::Split(_) => &["direction", "first", "second"],
        LayoutNode::Pane(_) => &["command", "focus"],
    };

    for key in mapping.keys().filter_map(serde_yaml::Value::as_str) {
        if !known_keys.contains(&key) {
            unknown_paths.push(format!("{path}.{key}"));
        }
    }

    if let LayoutNode::Split(split) = node {
        for (key, child_node) in [
            ("first", split.first.as_ref()),
            ("second", split.second.as_ref()),
        ] {
            if let Some(child_value) = mapping_value(value, key) {
                collect_layout_unknown_paths(
                    child_value,
                    child_node,
                    &format!("{path}.{key}"),
                    unknown_paths,
                );
            }
        }
    }
}
