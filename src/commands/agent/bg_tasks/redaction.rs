const REDACTED_CREDENTIAL: &str = "[REDACTED]";

pub(crate) fn redact_command_arguments(arguments: &[String]) -> Vec<String> {
    let mut redact_next = false;
    arguments
        .iter()
        .map(|argument| {
            if redact_next && !argument.starts_with('-') {
                redact_next = false;
                return REDACTED_CREDENTIAL.to_owned();
            }
            redact_next = false;

            if let Some((key, _)) = argument.split_once('=')
                && is_sensitive_key(key)
            {
                return format!("{key}={REDACTED_CREDENTIAL}");
            }
            if is_sensitive_header(argument) {
                return REDACTED_CREDENTIAL.to_owned();
            }
            if argument.starts_with('-') && is_sensitive_key(argument) {
                redact_next = true;
                return argument.clone();
            }
            argument.clone()
        })
        .collect()
}

fn is_sensitive_key(key: &str) -> bool {
    let key = key.trim_start_matches('-');
    let characters = key.chars().collect::<Vec<_>>();
    let mut words = Vec::new();
    let mut current_word = String::new();

    for (index, character) in characters.iter().copied().enumerate() {
        if !character.is_ascii_alphanumeric() {
            if !current_word.is_empty() {
                words.push(std::mem::take(&mut current_word));
            }
            continue;
        }

        let previous = index
            .checked_sub(1)
            .and_then(|previous_index| characters.get(previous_index))
            .copied();
        let next = characters.get(index + 1).copied();
        let camel_case_boundary = character.is_ascii_uppercase()
            && previous.is_some_and(|previous| {
                previous.is_ascii_lowercase()
                    || previous.is_ascii_digit()
                    || (previous.is_ascii_uppercase()
                        && next.is_some_and(|next| next.is_ascii_lowercase()))
            });
        if camel_case_boundary && !current_word.is_empty() {
            words.push(std::mem::take(&mut current_word));
        }
        current_word.push(character.to_ascii_lowercase());
    }
    if !current_word.is_empty() {
        words.push(current_word);
    }

    let compact_key = characters
        .iter()
        .filter(|character| character.is_ascii_alphanumeric())
        .map(|character| character.to_ascii_lowercase())
        .collect::<String>();
    let uppercase_identifier = characters
        .iter()
        .any(|character| character.is_ascii_uppercase())
        && !characters
            .iter()
            .any(|character| character.is_ascii_lowercase());

    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "token"
                | "password"
                | "passwd"
                | "secret"
                | "credential"
                | "credentials"
                | "authorization"
                | "auth"
        )
    }) {
        return true;
    }

    let known_key = (words.len() == 1
        && matches!(
            words[0].as_str(),
            "key"
                | "apikey"
                | "accesstoken"
                | "accesskey"
                | "privatekey"
                | "clientkey"
                | "signingkey"
        ))
        || words.windows(2).any(|pair| {
            matches!(
                (pair[0].as_str(), pair[1].as_str()),
                ("api", "key")
                    | ("access", "key")
                    | ("private", "key")
                    | ("client", "key")
                    | ("signing", "key")
            )
        });

    known_key
        || (uppercase_identifier
            && [
                "token",
                "password",
                "passwd",
                "secret",
                "credential",
                "credentials",
                "authorization",
                "auth",
                "apikey",
                "accesstoken",
                "accesskey",
                "privatekey",
                "clientkey",
                "signingkey",
            ]
            .iter()
            .any(|sensitive_suffix| compact_key.ends_with(sensitive_suffix)))
}

fn is_sensitive_header(argument: &str) -> bool {
    argument
        .split_once(':')
        .is_some_and(|(name, _)| is_sensitive_key(name.trim()))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{REDACTED_CREDENTIAL, redact_command_arguments};
    #[rstest]
    #[case::separate_token_value(
        &["a", "--token", "fixture-secret", "review"],
        vec!["a", "--token", REDACTED_CREDENTIAL, "review"],
    )]
    #[case::separate_password_value(
        &["a", "--password", "fixture-secret"],
        vec!["a", "--password", REDACTED_CREDENTIAL],
    )]
    #[case::camel_case_secret_key(
        &["a", "--clientSecret=fixture-secret"],
        vec!["a", "--clientSecret=[REDACTED]"],
    )]
    #[case::inline_api_key_value(
        &["a", "--api-key=fixture-secret"],
        vec!["a", "--api-key=[REDACTED]"],
    )]
    #[case::environment_api_key_value(
        &["API_KEY=fixture-secret"],
        vec!["API_KEY=[REDACTED]"],
    )]
    #[case::compact_access_key_value(
        &["ACCESSKEY=fixture-secret"],
        vec!["ACCESSKEY=[REDACTED]"],
    )]
    #[case::environment_token_value(
        &["GITHUB_TOKEN=fixture-secret"],
        vec!["GITHUB_TOKEN=[REDACTED]"],
    )]
    #[case::concatenated_uppercase_token_value(
        &["GITHUBTOKEN=fixture-secret"],
        vec!["GITHUBTOKEN=[REDACTED]"],
    )]
    #[case::concatenated_uppercase_secret_value(
        &["CLIENTSECRET=fixture-secret"],
        vec!["CLIENTSECRET=[REDACTED]"],
    )]
    #[case::auth_subcommand_is_preserved(
        &["a", "gh", "auth", "status"],
        vec!["a", "gh", "auth", "status"],
    )]
    #[case::author_flag_is_preserved(
        &["a", "gh", "pr", "list", "--author", "fixture-author"],
        vec!["a", "gh", "pr", "list", "--author", "fixture-author"],
    )]
    #[case::token_substring_is_not_sensitive(
        &["TOKENIZED=fixture-value"],
        vec!["TOKENIZED=fixture-value"],
    )]
    #[case::authorization_header_value(
        &["a", "-H", "Authorization: Bearer fixture-secret"],
        vec!["a", "-H", REDACTED_CREDENTIAL],
    )]
    fn redacts_credential_arguments(#[case] arguments: &[&str], #[case] expected: Vec<&str>) {
        let arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect::<Vec<_>>();

        assert_eq!(
            super::redact_command_arguments(&arguments),
            expected.into_iter().map(str::to_owned).collect::<Vec<_>>(),
        );
    }
}
