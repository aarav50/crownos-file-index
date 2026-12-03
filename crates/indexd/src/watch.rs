//! Follows the changes in the home folder, as Spotlight follows FSEvents: only the paths that
//! were made, written, renamed or removed are indexed again. Opening or reading a file is not a
//! change, so the daemon's own reads never wake it. There is no crawl on a timer; a full crawl
//! runs again only when the kernel dropped events.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use file_index::{Index, Throttle, crawl, index_path, is_skipped};
use notify::{
    Event, EventKind, RecursiveMode, Watcher,
    event::{ModifyKind, RenameMode},
};

/// Changes are collected until this long passes with none, so a burst (a git checkout, a
/// download) is indexed once.
const SETTLE: Duration = Duration::from_secs(2);
/// Changes that keep coming are still indexed this often.
const LONGEST_WAIT: Duration = Duration::from_secs(10);
/// The share of one core that indexing may use.
pub const CPU_SHARE: f32 = 0.25;

pub fn run(index: &Index, home: &Path, folders: Vec<PathBuf>) -> Result<()> {
    let (sender, receiver) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher =
        notify::recommended_watcher(sender).context("cannot start the file watcher")?;
    let mut watched = HashSet::new();
    watch_folders(&mut watcher, &mut watched, folders);
    log::info!("watching {} folders", watched.len());

    let mut changed: HashSet<PathBuf> = HashSet::new();
    let mut rescan = false;
    let mut first_change: Option<Instant> = None;
    loop {
        let waited_long = first_change.is_some_and(|first| first.elapsed() >= LONGEST_WAIT);
        let next = if waited_long {
            Err(mpsc::RecvTimeoutError::Timeout)
        } else {
            receiver.recv_timeout(SETTLE)
        };
        match next {
            Ok(Ok(event)) => {
                if event.need_rescan() {
                    rescan = true;
                } else if is_change(&event.kind) {
                    changed.extend(
                        event
                            .paths
                            .into_iter()
                            .filter(|path| !has_skipped_part(home, path)),
                    );
                }
                if (rescan || !changed.is_empty()) && first_change.is_none() {
                    first_change = Some(Instant::now());
                }
            }
            Ok(Err(error)) => log::warn!("file watch error: {error}"),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                first_change = None;
                let mut throttle = Throttle::new(CPU_SHARE);
                if std::mem::take(&mut rescan) {
                    changed.clear();
                    let summary = crawl(index, home, &mut throttle)?;
                    log::info!(
                        "events were dropped; crawled again: {} indexed, {} removed",
                        summary.indexed,
                        summary.removed
                    );
                    watch_folders(&mut watcher, &mut watched, summary.folders);
                } else {
                    apply_changes(index, &mut watcher, &mut watched, &mut changed, &mut throttle);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

/// Whether the event changed what the index holds: a path made, written, renamed or removed.
fn is_change(kind: &EventKind) -> bool {
    match kind {
        EventKind::Create(_) | EventKind::Remove(_) => true,
        EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any) => true,
        EventKind::Modify(ModifyKind::Name(mode)) => !matches!(mode, RenameMode::Other),
        _ => false,
    }
}

fn apply_changes(
    index: &Index,
    watcher: &mut impl Watcher,
    watched: &mut HashSet<PathBuf>,
    changed: &mut HashSet<PathBuf>,
    throttle: &mut Throttle,
) {
    if changed.is_empty() {
        return;
    }
    let count = changed.len();
    for path in changed.drain() {
        match index_path(index, &path, throttle) {
            Ok(new_folders) => watch_folders(watcher, watched, new_folders),
            Err(error) => log::warn!("cannot index {}: {error}", path.display()),
        }
        if !path.exists() && watched.remove(&path) {
            let _ = watcher.unwatch(&path);
        }
    }
    log::debug!("indexed {count} changed paths");
}

fn watch_folders(
    watcher: &mut impl Watcher,
    watched: &mut HashSet<PathBuf>,
    folders: Vec<PathBuf>,
) {
    for folder in folders {
        if watched.contains(&folder) {
            continue;
        }
        match watcher.watch(&folder, RecursiveMode::NonRecursive) {
            Ok(()) => {
                watched.insert(folder);
            }
            Err(error) => log::warn!("cannot watch {}: {error}", folder.display()),
        }
    }
}

/// Whether any part of `path` below `home` is one the crawl leaves out.
fn has_skipped_part(home: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(home) else {
        return true;
    };
    let mut current = home.to_path_buf();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        current.push(part);
        let is_last = parts.peek().is_none();
        if is_skipped(&current, !is_last || current.is_dir()) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind};

    use super::*;

    #[test]
    fn opening_and_reading_are_not_changes() {
        assert!(!is_change(&EventKind::Access(AccessKind::Any)));
        assert!(!is_change(&EventKind::Modify(ModifyKind::Metadata(
            MetadataKind::AccessTime
        ))));
        assert!(is_change(&EventKind::Create(CreateKind::File)));
        assert!(is_change(&EventKind::Modify(ModifyKind::Data(
            DataChange::Content
        ))));
        assert!(is_change(&EventKind::Modify(ModifyKind::Name(RenameMode::To))));
    }
}
