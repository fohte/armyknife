use crate::shared::sanitize::strip_angle_brackets;

pub(super) fn render(template: &str, session_id: &str, last_message: &str) -> String {
    template
        .replace("{session_id}", &strip_angle_brackets(session_id))
        .replace("{last_message}", &strip_angle_brackets(last_message))
}
