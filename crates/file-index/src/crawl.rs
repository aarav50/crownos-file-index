use std::{
    collections::HashSet,
    fs::Metadata,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use walkdir::WalkDir;

use crate::{
    Index, IndexError, Throttle, database::Stamp, extract::text_contents, filter::is_skipped,
};

/// Writes go in transactions of this many entries, so that a reader never waits long. The
/// throttle pauses between them.
const BATCH: usize = 200;

#[derive(Debug, Default)]
pub struct CrawlSummary {
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    /// Every folder the crawl went into, for the daemon to watch.
    pub folders: Vec<PathBuf>,
}

/// Brings the index of everything below `root` up to date and removes the entries below
/// `root` that are gone, pausing as `throttle` says between batches.
pub fn crawl(
    index: &Index,
    root: &Path,
    throttle: &mut Throttle,
) -> Result<CrawlSummary, IndexError> {
    let mut summary = CrawlSummary::default();
    let mut seen = HashSet::new();
    walk(index, root, &mut summary, &mut seen, throttle)?;
    let root_text = root.to_string_lossy();
    index.begin()?;
    for path in index.all_paths()? {
        let below_root = path.starts_with(&*root_text);
        if below_root && !seen.contains(&path) {
            summary.removed += index.remove(&path)?;
        }
    }
    index.commit()?;
    Ok(summary)
}

/// Brings one changed path up to date: removes it, and everything below it, when it is gone;
/// indexes a file again; walks a folder only when the index does not know it yet (it was made
/// or moved in), since a folder it knows has its own watch for what changes inside. Returns
/// the folders found, for the daemon to watch.
pub fn index_path(
    index: &Index,
    path: &Path,
    throttle: &mut Throttle,
) -> Result<Vec<PathBuf>, IndexError> {
    let path_text = path.to_string_lossy();
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        index.remove(&path_text)?;
        return Ok(Vec::new());
    };
    if is_skipped(path, metadata.is_dir()) {
        return Ok(Vec::new());
    }
    if metadata.is_dir() && index.stamp(&path_text)?.is_none() {
        let mut summary = CrawlSummary::default();
        walk(index, path, &mut summary, &mut HashSet::new(), throttle)?;
        put_entry(index, path, &metadata)?;
        return Ok(summary.folders);
    }
    put_entry(index, path, &metadata)?;
    Ok(Vec::new())
}

fn walk(
    index: &Index,
    root: &Path,
    summary: &mut CrawlSummary,
    seen: &mut HashSet<String>,
    throttle: &mut Throttle,
) -> Result<(), IndexError> {
    let entries = WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            entry.depth() == 0 || !is_skipped(entry.path(), entry.file_type().is_dir())
        })
        .filter_map(Result::ok);
    index.begin()?;
    let (mut pending, mut handled) = (0_usize, 0_usize);
    for entry in entries {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            summary.folders.push(entry.path().to_path_buf());
        }
        if entry.depth() == 0 {
            continue;
        }
        seen.insert(entry.path().to_string_lossy().into_owned());
        if put_entry(index, entry.path(), &metadata)? {
            summary.indexed += 1;
            pending += 1;
        } else {
            summary.unchanged += 1;
        }
        handled += 1;
        if handled % BATCH == 0 {
            if pending > 0 {
                index.commit()?;
                index.begin()?;
                pending = 0;
            }
            throttle.pause();
        }
    }
    index.commit()
}

/// Indexes one entry when its stamp changed; returns whether it wrote anything.
fn put_entry(index: &Index, path: &Path, metadata: &Metadata) -> Result<bool, IndexError> {
    let path_text = path.to_string_lossy();
    let stamp = stamp_of(metadata);
    if index.stamp(&path_text)? == Some(stamp) {
        return Ok(false);
    }
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let contents = (metadata.is_file())
        .then(|| text_contents(path, metadata.len()))
        .flatten();
    index.put(&path_text, stamp, &name, contents.as_deref())?;
    Ok(true)
}

fn stamp_of(metadata: &Metadata) -> Stamp {
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        });
    Stamp {
        modified,
        size: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
        is_dir: metadata.is_dir(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crawl_indexes_names_and_text_and_forgets_removed_files() -> Result<(), IndexError> {
        let root = std::env::temp_dir().join(format!("file-index-crawl-{}", std::process::id()));
        std::fs::create_dir_all(root.join("Documents")).ok();
        std::fs::create_dir_all(root.join("app/node_modules")).ok();
        std::fs::write(root.join("Documents/plan.md"), "the quarterly budget").ok();
        std::fs::write(root.join("app/node_modules/lib.js"), "budget").ok();
        let index = Index::open(&root.join(".index.sqlite"))?;

        let first = crawl(&index, &root, &mut Throttle::unlimited())?;
        assert_eq!(first.indexed, 3);
        let by_contents = index.search("quarter", 10)?;
        assert_eq!(by_contents.len(), 1);
        assert!(
            by_contents[0]
                .snippet
                .as_deref()
                .is_some_and(|text| text.contains("budget"))
        );
        assert_eq!(index.search("plan", 10)?[0].snippet, None);

        std::fs::remove_file(root.join("Documents/plan.md")).ok();
        let second = crawl(&index, &root, &mut Throttle::unlimited())?;
        assert_eq!(second.removed, 1);
        assert!(index.search("quarter", 10)?.is_empty());

        std::fs::remove_dir_all(&root).ok();
        Ok(())
    }
}
