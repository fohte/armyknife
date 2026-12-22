use std::collections::HashMap;

#[derive(Default)]
pub(super) struct CodexMessageIds {
    next_ordinals: HashMap<String, usize>,
}

impl CodexMessageIds {
    pub(super) fn candidate(&self, turn_id: Option<&str>) -> Option<String> {
        turn_id.map(|turn_id| {
            let ordinal = self.next_ordinals.get(turn_id).copied().unwrap_or_default();
            format!("{turn_id}:{ordinal}")
        })
    }

    pub(super) fn record(&mut self, turn_id: Option<&str>) {
        if let Some(turn_id) = turn_id {
            *self.next_ordinals.entry(turn_id.to_owned()).or_default() += 1;
        }
    }
}
