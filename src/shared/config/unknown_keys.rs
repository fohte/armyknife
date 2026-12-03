use super::LayoutNode;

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
        .get(&serde_yaml::Value::String(key.to_string()))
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
