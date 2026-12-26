use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use anyhow::Result;

pub(crate) const MAX_AGENT_FILE_BYTES: u64 = 10 * 1024 * 1024;
pub(crate) const FILE_TYPE_PREFIX_BYTES: usize = 64 * 1024;

pub(crate) struct ImageFile {
    pub(crate) bytes: Vec<u8>,
    pub(crate) mime_type: &'static str,
}

pub(crate) struct ImageMetadata {
    pub(crate) size: u64,
    pub(crate) mime_type: &'static str,
}

pub(crate) fn inspect_bounded_image(path: &Path, max_bytes: u64) -> Result<Option<ImageMetadata>> {
    let Some((mut file, size)) = open_bounded_file(path, max_bytes)? else {
        return Ok(None);
    };
    let mut prefix = Vec::with_capacity((size as usize).min(FILE_TYPE_PREFIX_BYTES));
    file.by_ref()
        .take(FILE_TYPE_PREFIX_BYTES as u64)
        .read_to_end(&mut prefix)?;
    if prefix.len() as u64 != size.min(FILE_TYPE_PREFIX_BYTES as u64) {
        return Ok(None);
    }
    let Some((mime_type, _)) = image_format_from_bytes(&prefix) else {
        return Ok(None);
    };
    Ok(Some(ImageMetadata { size, mime_type }))
}

pub(crate) fn read_bounded_image(path: &Path, max_bytes: u64) -> Result<Option<ImageFile>> {
    let Some((mut file, size)) = open_bounded_file(path, max_bytes)? else {
        return Ok(None);
    };
    let mut bytes = Vec::with_capacity(size as usize);
    file.by_ref()
        .take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size || bytes.len() as u64 > max_bytes {
        return Ok(None);
    }
    let Some((mime_type, _)) = image_format_from_bytes(&bytes) else {
        return Ok(None);
    };
    Ok(Some(ImageFile { bytes, mime_type }))
}

fn open_bounded_file(path: &Path, max_bytes: u64) -> Result<Option<(File, u64)>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => metadata,
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.len() > max_bytes {
        return Ok(None);
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) if error.raw_os_error() == Some(libc::ELOOP) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let opened_metadata = file.metadata()?;
    if !opened_metadata.is_file() || opened_metadata.len() != metadata.len() {
        return Ok(None);
    }
    Ok(Some((file, opened_metadata.len())))
}

const TEXT_EXTENSIONS: &[&str] = &[
    "txt",
    "text",
    "json",
    "yaml",
    "yml",
    "toml",
    "csv",
    "tsv",
    "xml",
    "rs",
    "ts",
    "tsx",
    "js",
    "jsx",
    "mjs",
    "cjs",
    "py",
    "sh",
    "bash",
    "zsh",
    "go",
    "java",
    "kt",
    "swift",
    "c",
    "h",
    "cpp",
    "hpp",
    "css",
    "scss",
    "sql",
    "graphql",
    "gql",
    "ini",
    "conf",
    "log",
    "env",
    "properties",
    "rb",
    "php",
    "cs",
    "scala",
    "clj",
    "ex",
    "exs",
    "hs",
    "pl",
    "pm",
    "r",
    "jl",
    "lua",
    "vim",
    "el",
    "sol",
    "tf",
    "hcl",
    "proto",
    "prisma",
    "patch",
    "diff",
    "lock",
];

pub(crate) fn image_format_from_bytes(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    let mime_type = if bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        "image/png"
    } else if bytes.starts_with(&[255, 216, 255]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return None;
    };
    let extension = match mime_type {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => return None,
    };
    Some((mime_type, extension))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FilePreviewType {
    Image,
    Markdown,
    Text,
    Video,
    Audio,
    Pdf,
    Html,
    Download,
}

pub(crate) fn file_preview_type(name: &str, bytes: &[u8]) -> FilePreviewType {
    let bytes = &bytes[..bytes.len().min(FILE_TYPE_PREFIX_BYTES)];
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    // Keep mismatched suffixes downloadable so a misleading name cannot select inline
    // media handling.
    if let Some((_, image_extension)) = image_format_from_bytes(bytes)
        && (extension.is_empty()
            || matches!(
                (extension.as_str(), image_extension),
                ("png", "png")
                    | ("jpg", "jpg")
                    | ("jpeg", "jpg")
                    | ("gif", "gif")
                    | ("webp", "webp")
            ))
    {
        return FilePreviewType::Image;
    }

    if extension == "pdf" && bytes.starts_with(b"%PDF-") {
        return FilePreviewType::Pdf;
    }
    if matches!(extension.as_str(), "html" | "htm") && is_utf8_prefix(bytes) {
        return FilePreviewType::Html;
    }
    if matches!(extension.as_str(), "mp4" | "mov") && bytes.get(4..8) == Some(b"ftyp") {
        return FilePreviewType::Video;
    }
    if matches!(extension.as_str(), "m4a" | "mp3")
        && (bytes.get(4..8) == Some(b"ftyp")
            || bytes.starts_with(b"ID3")
            || bytes
                .get(..2)
                .is_some_and(|prefix| prefix[0] == 0xff && prefix[1] & 0xe0 == 0xe0))
    {
        return FilePreviewType::Audio;
    }

    if !is_utf8_prefix(bytes) {
        return FilePreviewType::Download;
    }
    if matches!(extension.as_str(), "md" | "markdown") {
        return FilePreviewType::Markdown;
    }
    if is_text_file_name(name) {
        return FilePreviewType::Text;
    }
    FilePreviewType::Download
}

fn is_utf8_prefix(bytes: &[u8]) -> bool {
    match std::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    }
}

pub(crate) fn preview_type_from_mime(name: &str, mime_type: Option<&str>) -> FilePreviewType {
    match mime_type {
        Some("image/png") if extension_is(name, &["png"]) || extension_is_empty(name) => {
            FilePreviewType::Image
        }
        Some("image/jpeg") if extension_is(name, &["jpg", "jpeg"]) || extension_is_empty(name) => {
            FilePreviewType::Image
        }
        Some("image/gif") if extension_is(name, &["gif"]) || extension_is_empty(name) => {
            FilePreviewType::Image
        }
        Some("image/webp") if extension_is(name, &["webp"]) || extension_is_empty(name) => {
            FilePreviewType::Image
        }
        Some("application/pdf") if extension_is(name, &["pdf"]) => FilePreviewType::Pdf,
        Some("text/html") if extension_is(name, &["html", "htm"]) => FilePreviewType::Html,
        Some("video/mp4" | "video/quicktime") if extension_is(name, &["mp4", "mov"]) => {
            FilePreviewType::Video
        }
        Some("audio/mpeg" | "audio/mp4") if extension_is(name, &["mp3", "m4a"]) => {
            FilePreviewType::Audio
        }
        Some("text/markdown") if extension_is(name, &["md", "markdown"]) => {
            FilePreviewType::Markdown
        }
        Some("text/plain") if is_text_file_name(name) => FilePreviewType::Text,
        _ => FilePreviewType::Download,
    }
}

fn extension_is(name: &str, extensions: &[&str]) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extensions.contains(&extension.to_ascii_lowercase().as_str()))
}

fn extension_is_empty(name: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_none()
}

fn is_text_file_name(name: &str) -> bool {
    let basename = std::path::Path::new(name)
        .file_name()
        .and_then(|basename| basename.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        basename.as_str(),
        "dockerfile" | "makefile" | "justfile" | "containerfile"
    ) || TEXT_EXTENSIONS.contains(&extension.as_str())
}

const MAX_UPLOADED_NAME_BYTES: usize = 180;

/// The name a file uploaded from the browser is saved under. It returns its own results unchanged,
/// which the image route relies on to recognize saved names.
pub(crate) fn sanitize_filename(name: &str) -> String {
    let basename = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let replaced: String = basename.chars().map(uploaded_name_character).collect();
    let trimmed = trim_uploaded_name(&replaced);
    if trimmed.is_empty() {
        "attachment".to_owned()
    } else {
        truncate_uploaded_name(trimmed)
    }
}

fn uploaded_name_character(character: char) -> char {
    match character {
        // `~` separates the parts of a saved name.
        '<' | '>' | ':' | '"' | '|' | '?' | '*' | '$' | '`' | '~' => '_',
        // Invisible characters and bidirectional controls can disguise a name.
        '\u{061C}'
        | '\u{200B}'
        | '\u{200E}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2069}'
        | '\u{FEFF}' => '_',
        _ if character.is_control() => '_',
        '\u{3000}' => character,
        _ if character.is_whitespace() => ' ',
        _ => character,
    }
}

fn trim_uploaded_name(name: &str) -> &str {
    name.trim_matches(|character: char| character == '.' || character.is_whitespace())
}

/// Cuts a name to the byte limit, keeping its extension when a part of the stem still fits.
fn truncate_uploaded_name(name: &str) -> String {
    if name.len() <= MAX_UPLOADED_NAME_BYTES {
        return name.to_owned();
    }
    if let Some((stem, extension)) = name.rsplit_once('.') {
        let stem_limit = MAX_UPLOADED_NAME_BYTES.saturating_sub(extension.len() + 1);
        let stem = trim_uploaded_name(&stem[..stem.floor_char_boundary(stem_limit)]);
        if !stem.is_empty() {
            return format!("{stem}.{extension}");
        }
    }
    trim_uploaded_name(&name[..name.floor_char_boundary(MAX_UPLOADED_NAME_BYTES)]).to_owned()
}

pub(crate) fn sanitize_basename(name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .take(180)
        .collect();
    let sanitized = sanitized.trim_matches('.');
    if sanitized.is_empty() {
        "attachment".to_owned()
    } else {
        sanitized.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{FILE_TYPE_PREFIX_BYTES, FilePreviewType, file_preview_type, sanitize_filename};

    #[rstest]
    #[case::ascii_symbols("見本 (1) #2 50%.csv", "見本 (1) #2 50%.csv")]
    #[case::fullwidth_symbols_and_space(
        "議事録（第 3 回）　最終.pdf",
        "議事録（第 3 回）　最終.pdf"
    )]
    #[case::emoji("📎見本！.txt", "📎見本！.txt")]
    #[case::slash("../../見本.csv", "見本.csv")]
    #[case::backslash(r"..\..\見本.csv", "見本.csv")]
    #[case::absolute("/fixture/見本.csv", "見本.csv")]
    #[case::newline("見本\n- b.csv", "見本_- b.csv")]
    #[case::nul("見本\0.csv", "見本_.csv")]
    #[case::shell_characters("$(id)~a.csv", "_(id)_a.csv")]
    #[case::reserved_characters("a<b>c:d\"e|f?g*h`i", "a_b_c_d_e_f_g_h_i")]
    #[case::invisible_characters(
        "a\u{061C}b\u{200B}c\u{200E}d\u{202E}e\u{2066}f\u{FEFF}g",
        "a_b_c_d_e_f_g"
    )]
    #[case::other_spaces("a\u{00A0}b\u{202F}c\u{2028}d", "a b c d")]
    #[case::surrounding_dots_and_spaces(" .　見本.csv. 　", "見本.csv")]
    #[case::empty("", "attachment")]
    #[case::parent_directory("..", "attachment")]
    #[case::trailing_separator("見本/", "attachment")]
    #[case::long_name_keeps_extension(
        &format!("{}.pdf", "あ".repeat(100)),
        &format!("{}.pdf", "あ".repeat(58))
    )]
    #[case::long_name_without_extension(&"あ".repeat(100), &"あ".repeat(60))]
    #[case::long_extension(
        &format!("a.{}", "b".repeat(200)),
        &format!("a.{}", "b".repeat(178))
    )]
    #[case::no_room_for_the_stem(
        &format!("あ.{}", "b".repeat(178)),
        &format!("あ.{}", "b".repeat(176))
    )]
    fn sanitizes_uploaded_file_names(#[case] name: &str, #[case] expected: &str) {
        let sanitized = sanitize_filename(name);

        assert_eq!(
            (sanitize_filename(&sanitized), sanitized),
            (expected.to_owned(), expected.to_owned())
        );
    }

    #[rstest]
    #[case::markdown("notes.md", b"# Heading", FilePreviewType::Markdown)]
    #[case::source_code("main.rs", b"fn main() {}", FilePreviewType::Text)]
    #[case::html("page.html", b"<html><body>safe</body></html>", FilePreviewType::Html)]
    #[case::pdf("report.pdf", b"%PDF-1.7", FilePreviewType::Pdf)]
    #[case::mismatched_pdf("report.pdf", b"plain text", FilePreviewType::Download)]
    #[case::binary_text("source.rs", &[0xff, 0xfe], FilePreviewType::Download)]
    #[case::mismatched_image("photo.png", b"ordinary text", FilePreviewType::Download)]
    #[case::mismatched_image_extension("photo.jpg", &[137, 80, 78, 71, 13, 10, 26, 10], FilePreviewType::Download)]
    fn classifies_files_from_name_and_content(
        #[case] name: &str,
        #[case] bytes: &[u8],
        #[case] expected: FilePreviewType,
    ) {
        assert_eq!(file_preview_type(name, bytes), expected);
    }

    #[test]
    fn classifies_text_when_the_detection_prefix_ends_mid_character() {
        let mut bytes = vec![b'a'; FILE_TYPE_PREFIX_BYTES - 1];
        bytes.push(0xe3);

        assert_eq!(
            file_preview_type("notes.md", &bytes),
            FilePreviewType::Markdown
        );
    }
}
