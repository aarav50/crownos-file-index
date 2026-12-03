//! Keeps the CrownOS file index of the home folder current: one full crawl at start, which
//! skips what did not change since the last run, then a watch on each indexed folder.

mod meaning;
mod watch;

use std::{path::PathBuf, time::Instant};

use anyhow::{Context, Result};
use file_index::{Index, Throttle, crawl, default_database_path};

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .context("HOME is not set")?;
    let database = default_database_path()?;
    let index = Index::open(&database)
        .with_context(|| format!("cannot open the file index at {}", database.display()))?;

    let started = Instant::now();
    let summary = crawl(&index, &home, &mut Throttle::new(watch::CPU_SHARE))?;
    log::info!(
        "crawled {} in {:.1}s: {} indexed, {} unchanged, {} removed, {} folders",
        home.display(),
        started.elapsed().as_secs_f32(),
        summary.indexed,
        summary.unchanged,
        summary.removed,
        summary.folders.len()
    );
    let _meaning = meaning::start(&database, &home)
        .inspect_err(|error| log::warn!("search by meaning is off: {error:#}"))
        .ok()
        .flatten();
    watch::run(&index, &home, summary.folders)
}
