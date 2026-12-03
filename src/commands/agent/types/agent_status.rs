use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatus {
    pub kind: String,
    pub note: String,
    /// The time this status was set; absent for records written before timestamps were added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set_at: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arbitrary_status_names_survive_session_serialization() {
        let status = AgentStatus {
            kind: "needs_attention".to_string(),
            note: "review the proposal".to_string(),
            set_at: None,
        };

        assert_eq!(
            serde_json::from_value::<AgentStatus>(
                serde_json::to_value(&status).expect("status should serialize")
            )
            .expect("status should deserialize"),
            status,
        );
    }
}
