use std::time::{Duration, Instant};

use anyhow::Result;

use crate::shared::command;

const REPO_OWNER: &str = "fohte";
const REPO_NAME: &str = "armyknife";
const BIN_NAME: &str = "a";
const RELEASE_TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
];
const AUTHENTICATED_RELEASE_ASSET_RETRY_INTERVAL: Duration = Duration::from_secs(10);
const ANONYMOUS_RELEASE_ASSET_RETRY_INTERVAL: Duration = Duration::from_secs(60);
const RELEASE_ASSET_MAX_WAIT: Duration = Duration::from_secs(30 * 60);
const TOKEN_ENV_VARS: &[&str] = &["ARMYKNIFE_GITHUB_TOKEN", "GITHUB_TOKEN", "GH_TOKEN"];

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn gh_auth_token() -> Option<String> {
    if !command::is_command_available("gh") {
        return None;
    }
    let output = command::new("gh").args(["auth", "token"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn non_empty_trimmed(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn resolve_github_token_with<E, G>(env_lookup: E, gh_fallback: G) -> Option<String>
where
    E: Fn(&str) -> Option<String>,
    G: FnOnce() -> Option<String>,
{
    for name in TOKEN_ENV_VARS {
        if let Some(value) = env_lookup(name).and_then(|value| non_empty_trimmed(&value)) {
            return Some(value);
        }
    }
    gh_fallback().and_then(|value| non_empty_trimmed(&value))
}

fn resolve_github_token() -> Option<String> {
    resolve_github_token_with(env_var, gh_auth_token)
}

fn base_update_builder_with_authentication(
    current_version: &str,
) -> (self_update::backends::github::UpdateBuilder, bool) {
    let mut builder = self_update::backends::github::Update::configure();
    builder
        .repo_owner(REPO_OWNER)
        .repo_name(REPO_NAME)
        .bin_name(BIN_NAME)
        .current_version(current_version);
    let token = resolve_github_token();
    let is_authenticated = token.is_some();
    if let Some(token) = token {
        builder.auth_token(&token);
    }
    (builder, is_authenticated)
}

pub(super) fn latest_release_version(current_version: &str) -> Result<String> {
    let (builder, _) = base_update_builder_with_authentication(current_version);
    latest_release_version_from_builder(builder)
}

fn latest_release_version_from_builder(
    builder: self_update::backends::github::UpdateBuilder,
) -> Result<String> {
    let releases = builder.build()?.get_latest_release()?;
    let latest = releases
        .latest()
        .ok_or_else(self_update::errors::Error::no_release_found)?;
    Ok(latest.version().to_owned())
}

pub(super) fn download_release(
    current_version: &str,
    version: &str,
    candidate: &std::path::Path,
    show_download_progress: bool,
    show_output: bool,
) -> Result<self_update::VersionStatus> {
    let (builder, is_authenticated) = base_update_builder_with_authentication(current_version);
    download_release_from_builder(
        builder,
        version,
        candidate,
        show_download_progress,
        show_output,
        is_authenticated,
        std::thread::sleep,
    )
}

fn download_release_from_builder(
    mut builder: self_update::backends::github::UpdateBuilder,
    version: &str,
    candidate: &std::path::Path,
    show_download_progress: bool,
    show_output: bool,
    is_authenticated: bool,
    mut sleep: impl FnMut(Duration),
) -> Result<self_update::VersionStatus> {
    let tag = format!("v{}", super::versions::validate_version(version)?);
    builder
        .release_tag(&tag)
        .bin_install_path(candidate)
        .show_download_progress(show_download_progress)
        .no_confirm(true);
    let initial_updater = builder.build()?;
    builder.show_output(false);
    let retry_updater = builder.build()?;
    let started_at = Instant::now();
    let retry_interval = release_asset_retry_interval(is_authenticated);
    update_with_retry(
        || {
            let updater = if show_output {
                &initial_updater
            } else {
                &retry_updater
            };
            updater.update().map_err(anyhow::Error::new)
        },
        |duration| {
            if show_output {
                println!(
                    "Release assets are not available yet. Waiting {} seconds...",
                    duration.as_secs()
                );
            }
            sleep(duration);
        },
        || started_at.elapsed(),
        |error| show_output && should_retry_release_asset_error(error),
        retry_interval,
    )
}

fn release_asset_retry_interval(is_authenticated: bool) -> Duration {
    if is_authenticated {
        AUTHENTICATED_RELEASE_ASSET_RETRY_INTERVAL
    } else {
        ANONYMOUS_RELEASE_ASSET_RETRY_INTERVAL
    }
}

fn is_release_assets_pending(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<self_update::errors::Error>()
        .is_some_and(|error| {
            matches!(
                error,
                self_update::errors::Error::NoReleaseFound {
                    target: Some(_),
                    ..
                }
            )
        })
}

pub(super) fn should_ignore_auto_update_error(error: &anyhow::Error) -> bool {
    should_retry_release_asset_error(error)
}

pub(super) fn suppress_auto_update_error<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if should_ignore_auto_update_error(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn should_retry_release_asset_error(error: &anyhow::Error) -> bool {
    RELEASE_TARGETS.contains(&self_update::get_target()) && is_release_assets_pending(error)
}

fn update_with_retry<T, U, W, N, P>(
    mut update: U,
    mut wait: W,
    mut now: N,
    should_retry: P,
    retry_interval: Duration,
) -> Result<T>
where
    U: FnMut() -> Result<T>,
    W: FnMut(Duration),
    N: FnMut() -> Duration,
    P: Fn(&anyhow::Error) -> bool,
{
    let started_at = now();
    let mut pending_error = None;

    loop {
        if let Some(error) = pending_error
            .take()
            .filter(|_| now().saturating_sub(started_at) >= RELEASE_ASSET_MAX_WAIT)
        {
            return Err(error);
        }

        match update() {
            Ok(result) => return Ok(result),
            Err(error) if should_retry(&error) => {
                let elapsed = now().saturating_sub(started_at);
                if elapsed >= RELEASE_ASSET_MAX_WAIT {
                    return Err(error);
                }

                let wait_duration =
                    retry_interval.min(RELEASE_ASSET_MAX_WAIT.saturating_sub(elapsed));
                wait(wait_duration);
                pending_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use rstest::rstest;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::{
        download_release_from_builder, is_release_assets_pending,
        latest_release_version_from_builder, release_asset_retry_interval,
        resolve_github_token_with, suppress_auto_update_error, update_with_retry,
    };
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    ))]
    use crate::shared::update::run_blocking;

    #[derive(Clone, Copy)]
    enum PendingErrorCase {
        MissingTargetAsset,
        NoMatchingRelease,
        RateLimited,
    }

    fn pending_error(case: PendingErrorCase) -> self_update::errors::Error {
        match case {
            PendingErrorCase::MissingTargetAsset => {
                self_update::errors::Error::no_release_found_for_target(self_update::get_target())
            }
            PendingErrorCase::NoMatchingRelease => self_update::errors::Error::no_release_found(),
            PendingErrorCase::RateLimited => {
                self_update::errors::Error::http_status_error(429, "https://example.com/releases")
            }
        }
    }

    #[tokio::test]
    async fn resolves_latest_release_with_one_request_to_latest_endpoint() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/sample-owner/sample-repo/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v9.8.7",
                "created_at": "2026-01-01T00:00:00Z",
                "assets": [],
            })))
            .mount(&server)
            .await;

        let mut builder = self_update::backends::github::Update::configure();
        builder
            .repo_owner("sample-owner")
            .repo_name("sample-repo")
            .bin_name("sample-binary")
            .current_version("9.8.6")
            .api_base_url(server.uri());
        let version =
            tokio::task::spawn_blocking(move || latest_release_version_from_builder(builder))
                .await
                .expect("latest release request should complete")
                .expect("latest release should be resolved");
        let requests = server
            .received_requests()
            .await
            .expect("the request should be captured");
        let actual_requests = requests
            .iter()
            .map(|request| {
                (
                    request.method.to_string(),
                    request.url.path().to_owned(),
                    request.url.query().map(str::to_owned),
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (version, actual_requests),
            (
                "9.8.7".to_string(),
                vec![(
                    "GET".to_string(),
                    "/repos/sample-owner/sample-repo/releases/latest".to_string(),
                    None,
                )],
            ),
        );
    }

    #[tokio::test]
    async fn downloads_the_requested_release_tag() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/repos/sample-owner/sample-repo/releases/tags/v9.8.6"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v9.8.6",
                "created_at": "2026-01-01T00:00:00Z",
                "assets": [],
            })))
            .mount(&server)
            .await;

        let mut builder = self_update::backends::github::Update::configure();
        builder
            .repo_owner("sample-owner")
            .repo_name("sample-repo")
            .bin_name("sample-binary")
            .current_version("9.8.5")
            .api_base_url(server.uri());
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let candidate = temp_dir.path().join("candidate");
        let requested_candidate = candidate.clone();
        let result = tokio::task::spawn_blocking(move || {
            download_release_from_builder(
                builder,
                "9.8.6",
                &requested_candidate,
                false,
                false,
                false,
                std::thread::sleep,
            )
        })
        .await
        .expect("release download request should complete");
        let requests = server
            .received_requests()
            .await
            .expect("the request should be captured");
        let actual_paths = requests
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect::<Vec<_>>();

        assert_eq!(
            (
                result.as_ref().is_err_and(is_release_assets_pending),
                actual_paths,
            ),
            (
                true,
                vec!["/repos/sample-owner/sample-repo/releases/tags/v9.8.6".to_string()],
            ),
        );
    }

    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    ))]
    // multi_thread keeps the mock server responding while the test's own task is blocked.
    #[tokio::test(flavor = "multi_thread")]
    async fn downloads_an_asset_published_after_many_pending_responses() {
        // Each request costs 2 of the 128 units of tokio's cooperative budget.
        const PENDING_RESPONSES: u64 = 64;

        let server = MockServer::start().await;
        let release = |assets: serde_json::Value| {
            ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v9.8.6",
                "created_at": "2026-01-01T00:00:00Z",
                "assets": assets,
            }))
        };
        let tag_path = "/repos/sample-owner/sample-repo/releases/tags/v9.8.6";
        Mock::given(method("GET"))
            .and(path(tag_path))
            .respond_with(release(json!([])))
            .up_to_n_times(PENDING_RESPONSES)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(tag_path))
            .respond_with(release(json!([{
                "name": format!("sample-binary-{}", self_update::get_target()),
                "url": format!("{}/asset", server.uri()),
            }])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/asset"))
            .respond_with(ResponseTemplate::new(200).set_body_string("new binary"))
            .mount(&server)
            .await;

        let mut builder = self_update::backends::github::Update::configure();
        builder
            .repo_owner("sample-owner")
            .repo_name("sample-repo")
            .bin_name("sample-binary")
            .current_version("9.8.5")
            .api_base_url(server.uri());
        let temp_dir = tempfile::tempdir().expect("temporary directory should be created");
        let candidate = temp_dir.path().join("candidate");
        let requested_candidate = candidate.clone();
        let (updated, waits) = run_blocking(move || {
            let mut waits = Vec::new();
            let status = download_release_from_builder(
                builder,
                "9.8.6",
                &requested_candidate,
                false,
                true,
                true,
                |duration| waits.push(duration),
            )?;
            Ok((status.is_updated(), waits))
        })
        .await
        .expect("the published asset should be downloaded");

        assert_eq!(
            (
                updated,
                waits,
                std::fs::read_to_string(&candidate).expect("candidate should be readable"),
            ),
            (
                true,
                vec![Duration::from_secs(10); PENDING_RESPONSES as usize],
                "new binary".to_string(),
            ),
        );
    }

    #[rstest]
    #[case::armyknife_wins_over_others(
        &[("ARMYKNIFE_GITHUB_TOKEN", "ak"), ("GITHUB_TOKEN", "gt"), ("GH_TOKEN", "ght")],
        Some("from-gh-cli"),
        Some("ak"),
    )]
    #[case::github_token_when_armyknife_absent(
        &[("GITHUB_TOKEN", "gt"), ("GH_TOKEN", "ght")],
        Some("from-gh-cli"),
        Some("gt"),
    )]
    #[case::gh_token_when_others_absent(&[("GH_TOKEN", "ght")], Some("from-gh-cli"), Some("ght"))]
    #[case::empty_env_falls_back_to_gh(
        &[("ARMYKNIFE_GITHUB_TOKEN", ""), ("GITHUB_TOKEN", "   ")],
        Some("from-gh-cli"),
        Some("from-gh-cli"),
    )]
    #[case::gh_output_trimmed(&[], Some("  trimmed\n"), Some("trimmed"))]
    #[case::gh_empty_returns_none(&[], Some("  \n"), None)]
    #[case::gh_unavailable_returns_none(&[], None, None)]
    fn resolves_github_token(
        #[case] env: &[(&str, &str)],
        #[case] gh_output: Option<&str>,
        #[case] expected: Option<&str>,
    ) {
        let env_map: std::collections::HashMap<String, String> = env
            .iter()
            .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
            .collect();
        let result = resolve_github_token_with(
            |name| env_map.get(name).cloned(),
            || gh_output.map(String::from),
        );
        assert_eq!(result, expected.map(String::from));
    }

    #[rstest]
    #[case::missing_target_asset(PendingErrorCase::MissingTargetAsset, true)]
    #[case::no_matching_release(PendingErrorCase::NoMatchingRelease, false)]
    #[case::rate_limited(PendingErrorCase::RateLimited, false)]
    fn detects_pending_asset_error(#[case] error_case: PendingErrorCase, #[case] expected: bool) {
        assert_eq!(
            is_release_assets_pending(&anyhow::Error::new(pending_error(error_case))),
            expected,
        );
    }

    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
    ))]
    #[rstest]
    #[case::pending_asset(PendingErrorCase::MissingTargetAsset, true)]
    #[case::no_matching_release(PendingErrorCase::NoMatchingRelease, false)]
    #[case::rate_limited(PendingErrorCase::RateLimited, false)]
    fn suppresses_only_pending_assets_for_auto_updates(
        #[case] error_case: PendingErrorCase,
        #[case] expected: bool,
    ) {
        let error = anyhow::Error::new(pending_error(error_case));
        let actual =
            suppress_auto_update_error::<()>(Err(error)).is_ok_and(|result| result.is_none());
        assert_eq!(actual, expected);
    }

    #[rstest]
    #[case::authenticated(true, Duration::from_secs(10))]
    #[case::anonymous(false, Duration::from_secs(60))]
    fn chooses_asset_retry_interval(#[case] authenticated: bool, #[case] expected: Duration) {
        assert_eq!(release_asset_retry_interval(authenticated), expected);
    }

    #[test]
    fn retries_asset_upload_until_the_release_is_available() {
        let attempts = Cell::new(0);
        let elapsed = Cell::new(Duration::ZERO);
        let waits = RefCell::new(Vec::new());
        let result = update_with_retry(
            || {
                let attempt = attempts.get();
                attempts.set(attempt + 1);
                if attempt < 2 {
                    Err(anyhow::anyhow!("pending"))
                } else {
                    Ok("updated")
                }
            },
            |duration| {
                waits.borrow_mut().push(duration);
                elapsed.set(elapsed.get() + duration);
            },
            || elapsed.get(),
            |error| error.to_string() == "pending",
            Duration::from_secs(10),
        );
        assert_eq!(
            (result.unwrap(), attempts.get(), waits.into_inner()),
            ("updated", 3, vec![Duration::from_secs(10); 2]),
        );
    }
}
