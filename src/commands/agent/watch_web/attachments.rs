use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::super::file_attachment_support::{image_format_from_bytes, sanitize_filename};
use super::super::store::WatchWebQueuedAttachment;
pub(super) use super::limits::MAX_REQUEST_BODY_BYTES as MAX_ATTACHMENT_BYTES;
pub(super) const MAX_ATTACHMENTS_PER_MESSAGE: usize = 16;
const MAX_STORAGE_BYTES: u64 = 1024 * 1024 * 1024;
const STORAGE_FILE_OVERHEAD_BYTES: u64 = 64 * 1024;
const ATTACHMENT_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const ATTACHMENT_PATHS_HEADING: &str = "Attached file(s):";
static STORAGE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
// Image URLs are written into Markdown comments, where spaces and parentheses break the link.
const IMAGE_URL_ENCODED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Request {
    pub(super) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mime_type: Option<String>,
    pub(super) size: usize,
    pub(super) data: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LegacyImageRequest {
    pub(super) mime_type: String,
    pub(super) size: usize,
    pub(super) data: String,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Attachment {
    pub(super) name: String,
    pub(super) bytes: Vec<u8>,
    kind: AttachmentKind,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct SavedAttachment {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) image_source: Option<String>,
}

pub(super) fn queued_attachments(attachments: &[SavedAttachment]) -> Vec<WatchWebQueuedAttachment> {
    attachments
        .iter()
        .map(|attachment| match &attachment.image_source {
            Some(source) => WatchWebQueuedAttachment::Image {
                source: source.clone(),
                path: Some(attachment.path.to_string_lossy().into_owned()),
            },
            None => WatchWebQueuedAttachment::File {
                name: attachment.name.clone(),
                path: Some(attachment.path.to_string_lossy().into_owned()),
            },
        })
        .collect()
}

/// Reads saved attachments back into the shape a message request accepts.
pub(super) fn restore(attachments: &[WatchWebQueuedAttachment]) -> anyhow::Result<Vec<Request>> {
    attachments
        .iter()
        .map(|attachment| {
            let (name, path) = match attachment {
                WatchWebQueuedAttachment::File { name, path } => (Some(name.clone()), path),
                WatchWebQueuedAttachment::Image { path, .. } => (None, path),
            };
            let path = Path::new(path.as_deref().context("attachment has no saved path")?);
            let bytes =
                fs::read(path).with_context(|| format!("read attachment {}", path.display()))?;
            let mime_type = match attachment {
                WatchWebQueuedAttachment::Image { .. } => {
                    image_format_from_bytes(&bytes).map(|(mime_type, _)| mime_type.to_owned())
                }
                WatchWebQueuedAttachment::File { .. } => None,
            };
            let name = match name {
                Some(name) => name,
                // Saved as `{uuid}~image~{name}`.
                None => path
                    .file_name()
                    .and_then(|file_name| file_name.to_str())
                    .and_then(|file_name| file_name.splitn(3, '~').nth(2))
                    .context("attachment has no file name")?
                    .to_owned(),
            };
            Ok(Request {
                name,
                mime_type,
                size: bytes.len(),
                data: STANDARD.encode(bytes),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum AttachmentKind {
    Image,
    File,
}

#[derive(Debug, Error)]
pub(super) enum ValidationError {
    #[error("a message cannot include more than 16 file attachments")]
    TooManyAttachments,
    #[error("file attachments exceed the 50 MiB limit")]
    TooLarge,
    #[error("unsupported image type: {0}")]
    UnsupportedImageType(String),
    #[error("file attachment data is invalid")]
    InvalidData,
}

pub(super) fn validate(
    attachments: Vec<Request>,
    legacy_images: Vec<LegacyImageRequest>,
) -> Result<Vec<Attachment>, ValidationError> {
    if attachments.len() + legacy_images.len() > MAX_ATTACHMENTS_PER_MESSAGE {
        return Err(ValidationError::TooManyAttachments);
    }
    let total_size = attachments
        .iter()
        .map(|attachment| attachment.size)
        .chain(legacy_images.iter().map(|image| image.size))
        .try_fold(0_usize, |total, size| {
            total
                .checked_add(size)
                .filter(|size| *size <= MAX_ATTACHMENT_BYTES)
                .ok_or(ValidationError::TooLarge)
        })?;
    if total_size > MAX_ATTACHMENT_BYTES {
        return Err(ValidationError::TooLarge);
    }
    let attachments = attachments
        .into_iter()
        .map(|attachment| {
            let bytes = STANDARD
                .decode(attachment.data)
                .map_err(|_| ValidationError::InvalidData)?;
            if bytes.len() != attachment.size {
                return Err(ValidationError::InvalidData);
            }
            let extension = preview_extension(attachment.mime_type.as_deref(), &bytes);
            let (name, kind) = if let Some(extension) = extension {
                (
                    ensure_image_extension(attachment.name, extension),
                    AttachmentKind::Image,
                )
            } else {
                (attachment.name, AttachmentKind::File)
            };
            Ok(Attachment { name, bytes, kind })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let legacy_images = legacy_images
        .into_iter()
        .map(validate_legacy_image)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(attachments.into_iter().chain(legacy_images).collect())
}

fn preview_extension(mime_type: Option<&str>, bytes: &[u8]) -> Option<&'static str> {
    let (detected_mime_type, extension) = image_format_from_bytes(bytes)?;
    (mime_type? == detected_mime_type).then_some(extension)
}

fn ensure_image_extension(name: String, extension: &str) -> String {
    let name = sanitize_filename(&name);
    if image_extension_from_name(&name) == Some(extension) {
        name
    } else {
        // Sanitizing again makes room for the extension within the name limit.
        sanitize_filename(&format!("{name}.{extension}"))
    }
}

fn image_extension_from_name(name: &str) -> Option<&'static str> {
    match Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())?
        .to_ascii_lowercase()
        .as_str()
    {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpg"),
        "gif" => Some("gif"),
        "webp" => Some("webp"),
        _ => None,
    }
}

fn validate_legacy_image(image: LegacyImageRequest) -> Result<Attachment, ValidationError> {
    if !matches!(
        image.mime_type.as_str(),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return Err(ValidationError::UnsupportedImageType(image.mime_type));
    }
    let bytes = STANDARD
        .decode(image.data)
        .map_err(|_| ValidationError::InvalidData)?;
    let Some((detected_mime_type, extension)) = image_format_from_bytes(&bytes) else {
        return Err(ValidationError::InvalidData);
    };
    if bytes.len() != image.size || detected_mime_type != image.mime_type {
        return Err(ValidationError::InvalidData);
    }
    Ok(Attachment {
        name: format!("legacy-image.{extension}"),
        bytes,
        kind: AttachmentKind::Image,
    })
}

pub(super) fn save(
    attachments: Vec<Attachment>,
    directory: Option<PathBuf>,
) -> anyhow::Result<Vec<SavedAttachment>> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    let _guard = STORAGE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| anyhow::anyhow!("file attachment storage lock is poisoned"))?;
    let directory = directory.unwrap_or(
        crate::shared::dirs::armyknife_state_dir()
            .context("user state directory is unavailable")?
            .join("agent-watch-images"),
    );
    create_private_directory(&directory)?;
    prune_expired(&directory)?;
    let existing_usage = directory_usage_bytes(&directory)?;
    let incoming_usage = attachments.iter().try_fold(0_u64, |total, attachment| {
        let attachment_usage =
            (attachment.bytes.len() as u64).checked_add(STORAGE_FILE_OVERHEAD_BYTES)?;
        total.checked_add(attachment_usage)
    });
    let Some(incoming_usage) = incoming_usage else {
        anyhow::bail!("file attachment storage size overflow");
    };
    if existing_usage.saturating_add(incoming_usage) > MAX_STORAGE_BYTES {
        anyhow::bail!("file attachment storage is full");
    }
    let mut saved = Vec::with_capacity(attachments.len());
    let mut paths = Vec::with_capacity(attachments.len());
    for attachment in attachments {
        match save_one(&directory, attachment) {
            Ok(attachment) => {
                paths.push(attachment.path.clone());
                saved.push(attachment);
            }
            Err(error) => {
                remove_files_unlocked(&paths);
                return Err(error);
            }
        }
    }
    Ok(saved)
}

pub(super) fn remove(paths: &[PathBuf]) {
    let _guard = STORAGE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    remove_files_unlocked(paths);
}

fn remove_files_unlocked(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

pub(super) fn append_paths_to_message(content: String, attachment_paths: &[PathBuf]) -> String {
    if attachment_paths.is_empty() {
        return content;
    }
    let paths = attachment_paths
        .iter()
        .map(|path| format!("- {}", path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    if content.trim().is_empty() {
        format!("Please inspect the attached file(s):\n{paths}")
    } else {
        format!(
            indoc::indoc! {"
                {}

                {}
            "},
            content,
            format!("{ATTACHMENT_PATHS_HEADING}\n{paths}")
        )
        .trim_end()
        .to_string()
    }
}

/// The names of the non-image files in the list that [`append_paths_to_message`] ends a message
/// with. `comment` is the saved one, which holds no path of a saved attachment.
pub(super) fn attached_file_names(message: &str, comment: Option<&str>) -> Vec<String> {
    let Some((_, list)) = message.rsplit_once(ATTACHMENT_PATHS_HEADING) else {
        return Vec::new();
    };
    // A list that the comment also has was written by the user.
    if comment.is_some_and(|comment| comment.contains(list)) {
        return Vec::new();
    }
    list.lines()
        .filter_map(|line| {
            let file_name = Path::new(line.strip_prefix("- ")?).file_name()?.to_str()?;
            let (_, name) = file_name.split_once("~file~")?;
            Some(name.to_owned())
        })
        .collect()
}

pub(super) fn append_image_previews_to_comment(
    comment: Option<String>,
    attachments: &[SavedAttachment],
) -> Option<String> {
    let previews = attachments
        .iter()
        .filter_map(|attachment| {
            attachment.image_source.as_deref().map(|source| {
                format!(
                    "![{}]({source})",
                    escape_markdown_image_alt(&attachment.name)
                )
            })
        })
        .collect::<Vec<_>>();
    if previews.is_empty() {
        return comment;
    }

    let previews = previews.join("\n");
    Some(match comment.filter(|comment| !comment.is_empty()) {
        Some(comment) => format!(
            indoc::indoc! {"
                {}

                {}
            "},
            comment, previews
        )
        .trim_end()
        .to_string(),
        None => previews,
    })
}

fn escape_markdown_image_alt(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for character in name.chars() {
        if matches!(character, '\\' | '[' | ']') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn prune_expired(directory: &Path) -> std::io::Result<()> {
    let now = SystemTime::now();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let metadata = entry.metadata()?;
        if now
            .duration_since(metadata.modified()?)
            .is_ok_and(|age| age >= ATTACHMENT_RETENTION)
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn directory_usage_bytes(directory: &Path) -> std::io::Result<u64> {
    fs::read_dir(directory)?.try_fold(0_u64, |size, entry| {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            return Ok(size);
        }
        let file_usage = entry
            .metadata()?
            .len()
            .checked_add(STORAGE_FILE_OVERHEAD_BYTES)
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "directory size overflow")
            })?;
        size.checked_add(file_usage).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "directory size overflow")
        })
    })
}

fn save_one(directory: &Path, attachment: Attachment) -> anyhow::Result<SavedAttachment> {
    let (kind, image) = match attachment.kind {
        AttachmentKind::Image => ("image", true),
        AttachmentKind::File => ("file", false),
    };
    let name = sanitize_filename(&attachment.name);
    let path = directory.join(format!("{}~{kind}~{}", uuid::Uuid::new_v4(), name,));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    if let Err(error) = file.write_all(&attachment.bytes) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    let path = path.canonicalize()?;
    let image_source = image.then(|| {
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        format!(
            "/api/images/{}",
            utf8_percent_encode(file_name, IMAGE_URL_ENCODED)
        )
    });
    Ok(SavedAttachment {
        path,
        name,
        image_source,
    })
}

fn create_private_directory(path: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "file attachment directory must not be a symlink",
            ));
        }
        Ok(metadata) if !metadata.is_dir() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotADirectory,
                "file attachment path is not a directory",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::create_dir_all(path)?,
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use rstest::rstest;

    use super::{
        Attachment, AttachmentKind, LegacyImageRequest, MAX_ATTACHMENT_BYTES, Request,
        SavedAttachment, ValidationError, append_image_previews_to_comment, validate,
    };

    const PNG_SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    const GIF_SIGNATURE: &[u8] = b"GIF89a";
    const WEBP_SIGNATURE: &[u8] = b"RIFF0000WEBP";

    #[rstest]
    #[case::opening_bracket("map[copy].png", r"![map\[copy\].png](/api/images/fixture.png)")]
    #[case::closing_bracket("map]copy.png", r"![map\]copy.png](/api/images/fixture.png)")]
    #[case::backslash("map\\copy.png", r"![map\\copy.png](/api/images/fixture.png)")]
    fn escapes_markdown_image_alt_text(#[case] name: &str, #[case] expected: &str) {
        let attachment = SavedAttachment {
            path: std::path::PathBuf::from("fixture.png"),
            name: name.to_string(),
            image_source: Some("/api/images/fixture.png".to_string()),
        };

        assert_eq!(
            append_image_previews_to_comment(None, &[attachment]),
            Some(expected.to_string())
        );
    }

    #[test]
    fn accepts_non_image_files_and_preserves_their_names() {
        let attachments =
            validate(vec![request("design.html", b"<main>Mock</main>")], vec![]).unwrap();

        assert_eq!(
            attachments,
            vec![Attachment {
                name: "design.html".to_string(),
                bytes: b"<main>Mock</main>".to_vec(),
                kind: AttachmentKind::File,
            }]
        );
    }

    #[rstest]
    #[case::nameless_png("image/png", "Pasted file", PNG_SIGNATURE, "Pasted file.png")]
    #[case::jpeg_with_another_extension(
        "image/jpeg",
        "diagram.png",
        b"\xff\xd8\xff",
        "diagram.png.jpg"
    )]
    #[case::gif("image/gif", "Pasted file", GIF_SIGNATURE, "Pasted file.gif")]
    #[case::webp("image/webp", "Pasted file", WEBP_SIGNATURE, "Pasted file.webp")]
    fn retains_previewable_image_types_in_saved_names(
        #[case] mime_type: &str,
        #[case] name: &str,
        #[case] bytes: &[u8],
        #[case] expected_name: &str,
    ) {
        let attachments =
            validate(vec![request_with_mime_type(name, mime_type, bytes)], vec![]).unwrap();

        assert_eq!(
            attachments,
            vec![Attachment {
                name: expected_name.to_string(),
                bytes: bytes.to_vec(),
                kind: AttachmentKind::Image,
            }]
        );
    }

    #[rstest]
    #[case::ascii("a".repeat(180), "a".repeat(176))]
    #[case::japanese("あ".repeat(100), "あ".repeat(58))]
    fn retains_the_image_extension_when_the_original_name_is_long(
        #[case] name: String,
        #[case] expected_stem: String,
    ) {
        let attachments = validate(
            vec![request_with_mime_type(&name, "image/png", PNG_SIGNATURE)],
            vec![],
        )
        .unwrap();

        assert_eq!(
            attachments,
            vec![Attachment {
                name: format!("{expected_stem}.png"),
                bytes: PNG_SIGNATURE.to_vec(),
                kind: AttachmentKind::Image,
            }]
        );
    }

    #[rstest]
    #[case::declared_size_over_limit(vec![Request {
        name: "large.bin".to_string(),
        mime_type: None,
        size: MAX_ATTACHMENT_BYTES + 1,
        data: String::new(),
    }], ValidationError::TooLarge)]
    #[case::decoded_size_mismatch(vec![Request {
        name: "mismatch.bin".to_string(),
        mime_type: None,
        size: 2,
        data: STANDARD.encode(b"x"),
    }], ValidationError::InvalidData)]
    fn rejects_oversized_or_invalid_data(
        #[case] attachments: Vec<Request>,
        #[case] expected: ValidationError,
    ) {
        assert_eq!(
            validate(attachments, vec![]).unwrap_err().to_string(),
            expected.to_string()
        );
    }

    #[test]
    fn validates_legacy_image_payloads_during_page_restarts() {
        let attachments = validate(
            vec![],
            vec![LegacyImageRequest {
                mime_type: "image/gif".to_string(),
                size: 6,
                data: STANDARD.encode(b"GIF89a"),
            }],
        )
        .unwrap();

        assert_eq!(
            attachments,
            vec![Attachment {
                name: "legacy-image.gif".to_string(),
                bytes: b"GIF89a".to_vec(),
                kind: AttachmentKind::Image,
            }]
        );
    }

    #[test]
    fn save_uses_unique_sanitized_names_without_leaving_the_attachment_directory() {
        let directory = tempfile::tempdir().unwrap();
        let paths = super::save(
            vec![
                Attachment {
                    name: "../design mock.html".to_string(),
                    bytes: b"one".to_vec(),
                    kind: AttachmentKind::File,
                },
                Attachment {
                    name: "../design mock.html".to_string(),
                    bytes: b"two".to_vec(),
                    kind: AttachmentKind::File,
                },
            ],
            Some(directory.path().to_path_buf()),
        )
        .unwrap();
        let canonical_directory = directory.path().canonicalize().unwrap();
        let snapshot = paths
            .iter()
            .map(|attachment| {
                let path = &attachment.path;
                let filename = path.file_name().unwrap().to_string_lossy();
                let sanitized_name = filename.split_once("~file~").unwrap().1.to_string();
                (
                    path.is_absolute(),
                    path.parent() == Some(canonical_directory.as_path()),
                    sanitized_name,
                    std::fs::read(path).unwrap(),
                )
            })
            .collect::<Vec<_>>();

        assert_eq!(
            (snapshot, paths[0].path != paths[1].path),
            (
                vec![
                    (true, true, "design mock.html".to_string(), b"one".to_vec(),),
                    (true, true, "design mock.html".to_string(), b"two".to_vec(),),
                ],
                true
            )
        );
    }

    #[rstest]
    #[case::parent_directory("../見本.csv", "見本.csv")]
    #[case::windows_parent_directory(r"..\..\見本.csv", "見本.csv")]
    #[case::absolute("/fixture/見本.csv", "見本.csv")]
    #[case::dots("..", "attachment")]
    #[case::newline("見本\n.csv", "見本_.csv")]
    #[case::nul("見本\0.csv", "見本_.csv")]
    fn save_creates_files_directly_under_the_attachment_directory(
        #[case] name: &str,
        #[case] expected_name: &str,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let saved = super::save(
            vec![Attachment {
                name: name.to_string(),
                bytes: b"data".to_vec(),
                kind: AttachmentKind::File,
            }],
            Some(directory.path().to_path_buf()),
        )
        .unwrap();
        let path = &saved[0].path;

        assert_eq!(
            (
                path.parent().map(std::path::Path::to_path_buf),
                path.file_name()
                    .and_then(|file_name| file_name.to_str())
                    .and_then(|file_name| file_name.split_once("~file~"))
                    .map(|(_, saved_name)| saved_name.to_string()),
            ),
            (
                Some(directory.path().canonicalize().unwrap()),
                Some(expected_name.to_string()),
            )
        );
    }

    #[test]
    fn save_rejects_when_the_retained_attachment_limit_is_reached() {
        let directory = tempfile::tempdir().unwrap();
        let occupied_path = directory.path().join("occupied.bin");
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&occupied_path)
            .unwrap()
            .set_len(super::MAX_STORAGE_BYTES - super::STORAGE_FILE_OVERHEAD_BYTES - 1)
            .unwrap();

        let error = super::save(
            vec![Attachment {
                name: "sample.bin".to_string(),
                bytes: b"data".to_vec(),
                kind: AttachmentKind::File,
            }],
            Some(directory.path().to_path_buf()),
        )
        .unwrap_err();

        assert_eq!(error.to_string(), "file attachment storage is full");
    }

    fn request(name: &str, bytes: &[u8]) -> Request {
        Request {
            name: name.to_string(),
            mime_type: None,
            size: bytes.len(),
            data: STANDARD.encode(bytes),
        }
    }

    fn request_with_mime_type(name: &str, mime_type: &str, bytes: &[u8]) -> Request {
        Request {
            name: name.to_string(),
            mime_type: Some(mime_type.to_string()),
            size: bytes.len(),
            data: STANDARD.encode(bytes),
        }
    }
}
