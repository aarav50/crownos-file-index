use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use file_index::{Index, Throttle, chunks, meaning::Passage, text_contents};

use super::{Meaning, load_store};

/// Files embedded between two writes to the index.
const FILES_PER_BATCH: usize = 16;
/// Passages read from the start of each file. A full passage costs the model about 200 ms of
/// CPU, so a file is known by its start: what a document or a source file is about is mostly
/// said there.
const PASSAGES_PER_FILE: usize = 2;
/// How often the worker looks for new text files when it has none.
const IDLE_CHECK: Duration = Duration::from_secs(15);
/// How often the vectors in memory are read again from the index, which drops the passages of
/// files that changed or went.
const RELOAD_EVERY: Duration = Duration::from_secs(10 * 60);
/// The share of the time the model may read; with one model thread, about half a core.
const CPU_SHARE: f32 = 0.5;

pub fn spawn(meaning: Arc<Meaning>, index: Index, skips: Vec<PathBuf>) -> Result<()> {
    std::thread::Builder::new()
        .name("meaning-worker".into())
        .spawn(move || {
            if let Err(error) = run(&meaning, &index, &skips) {
                log::error!("reading files by meaning stopped: {error:#}");
            }
        })
        .context("cannot start the meaning worker")?;
    Ok(())
}

fn run(meaning: &Meaning, index: &Index, skips: &[PathBuf]) -> Result<()> {
    let mut throttle = Throttle::new(CPU_SHARE);
    let mut reloaded = Instant::now();
    let mut done = 0_usize;
    let mut after = 0_i64;
    loop {
        let batch = index.unembedded(after, FILES_PER_BATCH)?;
        if batch.is_empty() {
            after = 0;
            if done > 0 {
                log::info!("{done} files read by meaning");
                done = 0;
            }
            if reloaded.elapsed() >= RELOAD_EVERY {
                *write(meaning) = load_store(index)?;
                reloaded = Instant::now();
            }
            std::thread::sleep(IDLE_CHECK);
            continue;
        }
        after = batch.last().map_or(after, |(file, _, _)| *file);
        let mut read = Vec::with_capacity(batch.len());
        for (file, path, size) in batch {
            let passages = if is_skipped(&path, skips) {
                Vec::new()
            } else {
                embed_file(meaning, &path, size, &mut throttle)
            };
            read.push((file, passages));
        }
        index.begin()?;
        for (file, passages) in &read {
            index.put_passages(*file, passages)?;
        }
        index.commit()?;
        let mut store = write(meaning);
        for (file, passages) in read {
            for (start, vector) in passages {
                store.insert(Passage { file, start }, &vector);
            }
            done += 1;
        }
    }
}

fn is_skipped(path: &str, skips: &[PathBuf]) -> bool {
    skips.iter().any(|folder| Path::new(path).starts_with(folder))
}

/// The vector of each passage of the file, or none when it cannot be read.
fn embed_file(meaning: &Meaning, path: &str, size: u64, throttle: &mut Throttle) -> Vec<(u32, Vec<f32>)> {
    let Some(text) = text_contents(Path::new(path), size) else {
        return Vec::new();
    };
    let passages: Vec<_> = chunks(&text).into_iter().take(PASSAGES_PER_FILE).collect();
    let texts: Vec<&str> = passages.iter().map(|chunk| chunk.text).collect();
    let embedded = match meaning.embedder.passages(&texts) {
        Ok(vectors) => passages
            .iter()
            .zip(vectors)
            .map(|(chunk, vector)| (u32::try_from(chunk.start).unwrap_or(u32::MAX), vector))
            .collect(),
        Err(error) => {
            log::warn!("cannot read {path} by meaning: {error}");
            Vec::new()
        }
    };
    throttle.pause();
    embedded
}

fn write(meaning: &Meaning) -> std::sync::RwLockWriteGuard<'_, file_index::meaning::VectorStore> {
    meaning
        .store
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
