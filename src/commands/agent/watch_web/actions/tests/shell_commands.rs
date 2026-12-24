use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use indoc::indoc;
use rstest::rstest;
use serde_json::json;
use tower::ServiceExt;

use super::super::CommandResult;
use super::{ActionContext, action_context, response_snapshot};

const PATH_SCRIPT: &str = r#"printf '\n__armyknife_path__%s\n' "$PATH""#;

fn add_file(path: &Path, mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

async fn list_shell_commands(context: &ActionContext, output: String) -> serde_json::Value {
    context.set_command_result(CommandResult {
        exit_code: 0,
        output,
        timed_out: false,
    });
    let request = Request::builder()
        .uri("/shell-commands")
        .body(Body::empty())
        .unwrap();
    let response = context.router().oneshot(request).await.unwrap();
    response_snapshot(response, context).await
}

#[rstest]
#[tokio::test]
async fn lists_executables_on_the_login_shell_path(action_context: ActionContext) {
    let root = action_context.temp_dir.path();
    add_file(&root.join("first/zeta"), 0o755);
    add_file(&root.join("first/alpha"), 0o755);
    add_file(&root.join("first/not-executable"), 0o644);
    add_file(&root.join("first/subdirectory/nested"), 0o755);
    add_file(&root.join("second/alpha"), 0o755);
    add_file(&root.join("not-a-directory"), 0o755);
    add_file(&root.join("relative/hidden"), 0o755);
    // Climbs from the current directory so the entry resolves without `chdir`.
    let relative = format!(
        "{}{}",
        "../".repeat(std::env::current_dir().unwrap().components().count()),
        root.join("relative").strip_prefix("/").unwrap().display(),
    );
    let mut path = ["first", "missing", "not-a-directory", "second"]
        .map(|name| root.join(name).display().to_string())
        .join(":");
    path = format!("{path}:{relative}");

    let body = list_shell_commands(
        &action_context,
        format!(
            indoc! {"
                profile output
                profile error

                __armyknife_path__{}
            "},
            path,
        ),
    )
    .await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::OK.as_u16(),
            "body": {"commands": [".", "alpha", "cd", "eval", "exec", "export", "source", "zeta"]},
            "calls": [{"kind": "execute-command", "cwd": "/", "command": PATH_SCRIPT, "timeoutSeconds": 30}],
        }),
    );
}

#[rstest]
#[case::no_marker("profile error")]
#[case::empty_path("__armyknife_path__")]
#[tokio::test]
async fn reports_an_error_when_path_is_unavailable(
    #[case] output: &str,
    action_context: ActionContext,
) {
    let body = list_shell_commands(&action_context, output.to_string()).await;

    assert_eq!(
        body,
        json!({
            "status": StatusCode::BAD_GATEWAY.as_u16(),
            "body": {
                "error": format!(
                    "failed to read PATH from the login shell (exit code 0, timed out: false): {output}",
                ),
            },
            "calls": [{"kind": "execute-command", "cwd": "/", "command": PATH_SCRIPT, "timeoutSeconds": 30}],
        }),
    );
}
