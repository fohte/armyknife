//! The file kind of `POST /api/references`, and `GET /api/references/file` for the content of
//! one such file. Both go through [`read`], so a path is linked only when it can be served.

use std::fs;
use std::io::Read;
use std::path::Path;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use crate::commands::agent::store;

const MAX_BYTES: u64 = 1024 * 1024;

/// A path as written in a message, with the session whose repository it names a file in.
#[derive(Deserialize, Serialize)]
pub(super) struct FileReference {
    session_id: String,
    path: String,
}

/// `content` is null when the path names no readable text file, so that the client can tell that
/// apart from a request that failed.
#[derive(Serialize)]
pub(super) struct FileContent {
    content: Option<String>,
}

/// Returns the references that name a readable text file.
pub(super) async fn lookup(
    store: store::WatchWebReadStore,
    references: Vec<FileReference>,
) -> Result<Vec<FileReference>, StatusCode> {
    blocking(move || {
        let mut found = Vec::new();
        for reference in references {
            if read(&store, &reference)?.is_some() {
                found.push(reference);
            }
        }
        Ok(found)
    })
    .await
}

pub(super) async fn content(
    State(store): State<store::WatchWebReadStore>,
    Query(reference): Query<FileReference>,
) -> Result<Json<FileContent>, StatusCode> {
    let content = blocking(move || read(&store, &reference)).await?;
    Ok(Json(FileContent { content }))
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(task)
        .await
        .map_err(anyhow::Error::from)
        .and_then(|result| result)
        .map_err(|error| {
            tracing::warn!(%error, "failed to read referenced files");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

fn read(
    store: &store::WatchWebReadStore,
    reference: &FileReference,
) -> anyhow::Result<Option<String>> {
    // A peer can be addressed by something other than a session ID, which the store rejects.
    if store::validate_session_id(&reference.session_id).is_err() {
        return Ok(None);
    }
    Ok(store
        .load_session(&reference.session_id)?
        .and_then(|session| read_text_file(&session.cwd, &reference.path)))
}

/// The content of `path` in the repository that `cwd` belongs to, if it is a UTF-8 text file of
/// at most [`MAX_BYTES`] that resolves to somewhere inside that repository.
fn read_text_file(cwd: &Path, path: &str) -> Option<String> {
    // A removed worktree under the main checkout resolves to the main checkout.
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists())?;
    let root = fs::canonicalize(root).ok()?;
    let resolved = fs::canonicalize(root.join(path)).ok()?;
    if !resolved.starts_with(&root) {
        return None;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Without O_NONBLOCK, opening a FIFO blocks until someone writes to it.
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(resolved).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    use axum::body::{Body, to_bytes};
    use axum::http::header::{CONTENT_TYPE, HOST, ORIGIN};
    use axum::http::{Request, StatusCode};
    use include_dir::{Dir, include_dir};
    use indoc::indoc;
    use rstest::{fixture, rstest};
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tower::ServiceExt;

    use super::{MAX_BYTES, read_text_file};
    use crate::commands::agent::store::{self, WatchWebReadStore};
    use crate::commands::agent::types::Session;
    use crate::commands::agent::watch_web::app_with_assets;

    static TEST_DIST: Dir<'static> =
        include_dir!("$CARGO_MANIFEST_DIR/src/commands/agent/watch_web/test_assets");

    const SOURCE: &str = indoc! {"
        export const RETRIES = 3
    "};

    struct Repo {
        _directory: TempDir,
        root: PathBuf,
    }

    fn write(path: &Path, content: impl AsRef<[u8]>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// A repository with a linked worktree, next to a file that is outside of both.
    #[fixture]
    fn repo() -> Repo {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("repo");
        write(&directory.path().join("outside.ts"), SOURCE);
        fs::create_dir_all(root.join(".git")).unwrap();
        write(&root.join("src/retry.ts"), SOURCE);
        write(&root.join(".worktrees/feature/.git"), "gitdir: elsewhere");
        write(&root.join(".worktrees/feature/src/branch.ts"), SOURCE);
        write(&root.join("nul.bin"), b"a\0b");
        write(&root.join("latin1.txt"), [b'a', 0xe9]);
        write(&root.join("limit.txt"), "a".repeat(MAX_BYTES as usize));
        write(&root.join("large.txt"), "a".repeat(MAX_BYTES as usize + 1));
        symlink(root.join("src/retry.ts"), root.join("alias.ts")).unwrap();
        symlink(directory.path().join("outside.ts"), root.join("escape.ts")).unwrap();
        Repo {
            _directory: directory,
            root,
        }
    }

    #[rstest]
    #[case::from_the_root("", "src/retry.ts", Some(SOURCE.to_owned()))]
    #[case::from_a_subdirectory_of_the_root("src", "src/retry.ts", Some(SOURCE.to_owned()))]
    #[case::not_relative_to_the_cwd("src", "retry.ts", None)]
    #[case::from_a_worktree(".worktrees/feature", "src/branch.ts", Some(SOURCE.to_owned()))]
    #[case::not_from_the_main_checkout(".worktrees/feature", "src/retry.ts", None)]
    #[case::from_a_removed_worktree(".worktrees/gone", "src/retry.ts", Some(SOURCE.to_owned()))]
    #[case::symlink_inside_the_root("", "alias.ts", Some(SOURCE.to_owned()))]
    #[case::symlink_leaving_the_root("", "escape.ts", None)]
    #[case::parent_leaving_the_root("", "../outside.ts", None)]
    #[case::missing("", "src/gone.ts", None)]
    #[case::directory("", "src", None)]
    #[case::nul_byte("", "nul.bin", None)]
    #[case::not_utf8("", "latin1.txt", None)]
    #[case::at_the_size_limit("", "limit.txt", Some("a".repeat(MAX_BYTES as usize)))]
    #[case::over_the_size_limit("", "large.txt", None)]
    fn reads_text_files_inside_the_repository(
        repo: Repo,
        #[case] cwd: &str,
        #[case] path: &str,
        #[case] expected: Option<String>,
    ) {
        assert_eq!(read_text_file(&repo.root.join(cwd), path), expected);
    }

    async fn respond(repo: &Repo, request: Request<Body>) -> (StatusCode, Value) {
        let sessions_dir = tempfile::tempdir().unwrap();
        let session: Session = serde_json::from_value(json!({
            "session_id": "fixture-session",
            "cwd": repo.root,
            "transcript_path": null,
            "tmux_info": null,
            "status": "stopped",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_message": null,
        }))
        .unwrap();
        store::save_session_to(sessions_dir.path(), &session).unwrap();

        let response = app_with_assets(&TEST_DIST, WatchWebReadStore::open(sessions_dir.path()))
            .oneshot(request)
            .await
            .unwrap();

        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    #[rstest]
    #[tokio::test]
    async fn the_lookup_returns_only_the_files_that_can_be_read(repo: Repo) {
        let found = json!({"session_id": "fixture-session", "path": "src/retry.ts"});
        let request = Request::builder()
            .method("POST")
            .uri("/api/references")
            .header(HOST, "localhost")
            .header(ORIGIN, "http://localhost")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"files": [
                    found,
                    {"session_id": "fixture-session", "path": "src/gone.ts"},
                    {"session_id": "unknown", "path": "src/retry.ts"},
                    {"session_id": "uds:/fixture.sock", "path": "src/retry.ts"},
                ]})
                .to_string(),
            ))
            .unwrap();

        assert_eq!(
            respond(&repo, request).await,
            (StatusCode::OK, json!({"sessions": [], "files": [found]})),
        );
    }

    #[rstest]
    #[case::found("src%2Fretry.ts", json!({"content": SOURCE}))]
    #[case::missing("src%2Fgone.ts", json!({"content": null}))]
    #[tokio::test]
    async fn the_content_route_serves_the_file(
        repo: Repo,
        #[case] path: &str,
        #[case] body: Value,
    ) {
        let request = Request::builder()
            .uri(format!(
                "/api/references/file?session_id=fixture-session&path={path}"
            ))
            .header(HOST, "localhost")
            .body(Body::empty())
            .unwrap();

        assert_eq!(respond(&repo, request).await, (StatusCode::OK, body));
    }
}
