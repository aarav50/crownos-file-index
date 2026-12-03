use std::path::Path;

/// Folders that hold build output, caches or packages: many files, none a person looks for.
const SKIPPED_FOLDERS: &[&str] = &[
    "node_modules",
    "target",
    "__pycache__",
    "venv",
    "build",
    "dist",
    "Trash",
];

/// Whether the crawl leaves this entry and everything below it out: hidden entries (a name
/// that starts with `.`) and the folders in [`SKIPPED_FOLDERS`].
pub fn is_skipped(path: &Path, is_dir: bool) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return true;
    };
    name.starts_with('.') || (is_dir && SKIPPED_FOLDERS.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_entries_and_build_folders_are_skipped() {
        assert!(is_skipped(Path::new("/home/u/.cache"), true));
        assert!(is_skipped(Path::new("/home/u/.bashrc"), false));
        assert!(is_skipped(Path::new("/home/u/app/node_modules"), true));
        assert!(is_skipped(Path::new("/home/u/app/target"), true));
        assert!(!is_skipped(Path::new("/home/u/Documents"), true));
        assert!(!is_skipped(Path::new("/home/u/notes/target"), false));
    }
}
