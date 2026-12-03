use std::{fs::File, io::Read, path::Path, process::Command, time::Duration};

use crate::utils::command::output_within;

/// A larger file is indexed by its name only.
const MAX_TEXT_FILE_BYTES: u64 = 1024 * 1024;
/// Only the start of a text file goes into the index.
const MAX_INDEXED_TEXT_BYTES: u64 = 256 * 1024;
/// A file whose first bytes hold a NUL byte is binary.
const BINARY_PROBE_BYTES: usize = 8 * 1024;
/// Only documents, notes, code and config that a person writes have their contents indexed.
/// Every other file, binary or generated text (lock files, logs, source maps, SVG), is
/// found by its name only.
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "rst", "org", "tex", "csv", "tsv", "rtf", "adoc", "rs", "py", "js",
    "ts", "jsx", "tsx", "go", "c", "h", "cpp", "hpp", "cc", "java", "kt", "swift", "rb", "php",
    "lua", "sh", "bash", "zsh", "fish", "sql", "html", "css", "scss", "vue", "svelte", "dart",
    "zig", "nix", "toml", "yaml", "yml", "ron", "ini", "conf", "cfg", "xml", "json",
];

/// A larger PDF is indexed by its name only.
const MAX_PDF_BYTES: u64 = 50 * 1024 * 1024;
/// Only the first pages of a PDF go into the index; the start of a document says what it is.
const PDF_PAGES: &str = "30";
/// A PDF whose text takes longer than this is indexed by its name only.
const PDF_TIME_LIMIT: Duration = Duration::from_secs(10);

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

fn has_text_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            let lowercase = extension.to_ascii_lowercase();
            TEXT_EXTENSIONS.contains(&lowercase.as_str())
        })
        && !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".min.js") || name.ends_with("-lock.json"))
}

/// The searchable text of a file, or `None` when it is not a text document or a PDF, is
/// binary, is too large or cannot be read.
pub fn text_contents(path: &Path, size: u64) -> Option<String> {
    if size == 0 {
        return None;
    }
    if has_extension(path, "pdf") {
        return pdf_text(path, size);
    }
    if size > MAX_TEXT_FILE_BYTES || !has_text_extension(path) {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(MAX_INDEXED_TEXT_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let probe = &bytes[..bytes.len().min(BINARY_PROBE_BYTES)];
    if probe.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The text of the first pages of a PDF, from Poppler's `pdftotext`.
fn pdf_text(path: &Path, size: u64) -> Option<String> {
    if size > MAX_PDF_BYTES {
        return None;
    }
    let mut command = Command::new("pdftotext");
    command
        .args(["-q", "-enc", "UTF-8", "-l", PDF_PAGES])
        .arg(path)
        .arg("-");
    let bytes = output_within(command, PDF_TIME_LIMIT, MAX_INDEXED_TEXT_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!words.is_empty()).then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_read_and_binary_is_not() {
        let dir = std::env::temp_dir().join(format!("file-index-extract-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let text = dir.join("note.txt");
        let binary = dir.join("blob.txt");
        let lock = dir.join("Cargo.lock");
        let minified = dir.join("app.min.js");
        std::fs::write(&text, "quarterly budget").ok();
        std::fs::write(&binary, [0_u8, 159, 146, 150]).ok();
        std::fs::write(&lock, "version = 4").ok();
        std::fs::write(&minified, "var a=1").ok();
        assert_eq!(
            text_contents(&text, 16).as_deref(),
            Some("quarterly budget")
        );
        assert_eq!(text_contents(&binary, 4), None);
        assert_eq!(text_contents(&lock, 11), None);
        assert_eq!(text_contents(&minified, 7), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
