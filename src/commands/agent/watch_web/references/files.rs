//! The file kind of `POST /api/references`, and `GET /api/references/file` for the content of
//! one such file. Both go through [`read_text_file`], so a path is linked only when it can be
//! served.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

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

#[derive(Serialize)]
pub(super) struct FoundFile {
    #[serde(flatten)]
    reference: FileReference,
    /// The path from the root of the repository, for a file named by its absolute path.
    #[serde(skip_serializing_if = "Option::is_none")]
    relative_path: Option<String>,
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
) -> Result<Vec<FoundFile>, StatusCode> {
    blocking(move || {
        // One request names many paths of the same few sessions.
        let mut roots = HashMap::new();
        let mut found = Vec::new();
        for reference in references {
            let root = match roots.entry(reference.session_id.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(session_root(&store, &reference.session_id)?),
            };
            if let Some(root) = root.as_deref()
                && read_text_file(root, &reference.path).is_some()
            {
                let relative_path = relative_path(root, &reference.path);
                found.push(FoundFile {
                    reference,
                    relative_path,
                });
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
    let content = blocking(move || {
        Ok(session_root(&store, &reference.session_id)?
            .and_then(|root| read_text_file(&root, &reference.path)))
    })
    .await?;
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

/// The root of the repository that the session works in.
fn session_root(
    store: &store::WatchWebReadStore,
    session_id: &str,
) -> anyhow::Result<Option<PathBuf>> {
    // A peer can be addressed by something other than a session ID, which the store rejects.
    if store::validate_session_id(session_id).is_err() {
        return Ok(None);
    }
    Ok(store
        .load_session(session_id)?
        .and_then(|session| repository_root(&session.cwd)))
}

/// The root of the repository that `cwd` belongs to.
fn repository_root(cwd: &Path) -> Option<PathBuf> {
    // A removed worktree under the main checkout resolves to the main checkout.
    let root = cwd.ancestors().find(|dir| dir.join(".git").exists())?;
    fs::canonicalize(root).ok()
}

/// The content of `path` under `root`, if it is a UTF-8 text file of at most [`MAX_BYTES`] that
/// resolves to somewhere inside `root`.
fn read_text_file(root: &Path, path: &str) -> Option<String> {
    let resolved = log_unreadable(fs::canonicalize(root.join(path)), path)?;
    if !resolved.starts_with(root) {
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
    let file = log_unreadable(options.open(resolved), path)?;
    if !log_unreadable(file.metadata(), path)?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    log_unreadable(file.take(MAX_BYTES + 1).read_to_end(&mut bytes), path)?;
    if bytes.len() as u64 > MAX_BYTES || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// `path` from `root`, if `path` is absolute.
fn relative_path(root: &Path, path: &str) -> Option<String> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return None;
    }
    let relative = match path.strip_prefix(root) {
        Ok(relative) => relative.to_path_buf(),
        // The path reaches the repository through a symlink.
        Err(_) => fs::canonicalize(path)
            .ok()?
            .strip_prefix(root)
            .ok()?
            .to_path_buf(),
    };
    relative.to_str().map(str::to_owned)
}

/// Logs why a file could not be read, unless it is only not there. The client reports every
/// failure as a file that is gone, so the log is the one place that tells them apart.
fn log_unreadable<T>(result: std::io::Result<T>, path: &str) -> Option<T> {
    result
        .inspect_err(|error| {
            if !matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) {
                tracing::warn!(%error, path, "failed to read a referenced file");
            }
        })
        .ok()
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

    use super::{MAX_BYTES, read_text_file, repository_root};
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
        symlink(&root, directory.path().join("repo-link")).unwrap();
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
        let content =
            repository_root(&repo.root.join(cwd)).and_then(|root| read_text_file(&root, path));
        assert_eq!(content, expected);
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
        let absolute = repo.root.join("src/retry.ts");
        let linked = repo.root.with_file_name("repo-link").join("src/retry.ts");
        let outside = repo.root.with_file_name("outside.ts");
        let request = Request::builder()
            .method("POST")
            .uri("/api/references")
            .header(HOST, "localhost")
            .header(ORIGIN, "http://localhost")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"files": [
                    found,
                    {"session_id": "fixture-session", "path": absolute},
                    {"session_id": "fixture-session", "path": linked},
                    {"session_id": "fixture-session", "path": outside},
                    {"session_id": "fixture-session", "path": "src/gone.ts"},
                    {"session_id": "unknown", "path": "src/retry.ts"},
                    {"session_id": "uds:/fixture.sock", "path": "src/retry.ts"},
                ]})
                .to_string(),
            ))
            .unwrap();

        let none = json!({"found": [], "failed": []});
        assert_eq!(
            respond(&repo, request).await,
            (
                StatusCode::OK,
                json!({
                    "sessions": [],
                    "files": [
                        found,
                        {
                            "session_id": "fixture-session",
                            "path": absolute,
                            "relative_path": "src/retry.ts",
                        },
                        {
                            "session_id": "fixture-session",
                            "path": linked,
                            "relative_path": "src/retry.ts",
                        },
                    ],
                    "tasks": none,
                    "taskIds": none,
                    "taskSessions": none,
                    "github": none,
                    "cards": none,
                }),
            ),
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
