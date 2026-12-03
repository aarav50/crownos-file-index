use std::{path::{Path, PathBuf}, sync::Arc};

use anyhow::{Context, Result};
use crownos_ipc::{RemoteError, ServiceBuilder, blocking};
use file_index::{
    Index,
    protocol::{RelatedFile, protocol},
    text_contents,
};

use super::Meaning;

/// A passage scoring below this is no nearer the search than unrelated text is.
const MIN_SCORE: f32 = 0.62;
/// The most files one search returns.
const MOST_RESULTS: u32 = 20;
/// Characters of the matching passage shown with a file.
const PASSAGE_CHARS: usize = 160;

pub fn spawn(meaning: Arc<Meaning>, database: PathBuf) -> Result<()> {
    let mut server = ServiceBuilder::new(protocol::SERVICE)
        .build()
        .context("cannot serve crownos-file-index")?;
    std::thread::Builder::new()
        .name("meaning-service".into())
        .spawn(move || {
            let index = match Index::open_read_only(&database) {
                Ok(index) => index,
                Err(error) => {
                    log::error!("the meaning service cannot read the index: {error}");
                    return;
                }
            };
            let mut handler = Handler { meaning, index };
            let served = blocking::serve(&mut server, |server, peer, message| {
                protocol::dispatch(&mut handler, server, peer, message).map(|()| true)
            });
            if let Err(error) = served {
                log::error!("the meaning service stopped: {error}");
            }
        })
        .context("cannot start the meaning service")?;
    Ok(())
}

struct Handler {
    meaning: Arc<Meaning>,
    index: Index,
}

impl protocol::Handler for Handler {
    fn related(&mut self, query: String, limit: u32) -> Result<Vec<RelatedFile>, RemoteError> {
        let vector = self
            .meaning
            .embedder
            .query(&query)
            .map_err(|error| RemoteError::handler(error.to_string()))?;
        let limit = limit.min(MOST_RESULTS) as usize;
        let nearest = self
            .meaning
            .store
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .nearest(&vector, limit * 2, MIN_SCORE);
        Ok(nearest
            .into_iter()
            .filter_map(|found| {
                let path = self.index.path_of(found.passage.file).ok().flatten()?;
                let passage = passage_at(Path::new(&path), found.passage.start as usize)?;
                Some(RelatedFile {
                    path,
                    passage,
                    score: found.score,
                })
            })
            .take(limit)
            .collect())
    }
}

/// The start of the passage at byte `start` of the file's text, on one line.
fn passage_at(path: &Path, start: usize) -> Option<String> {
    let size = std::fs::metadata(path).ok()?.len();
    let text = text_contents(path, size)?;
    let start = (0..=start.min(text.len()))
        .rev()
        .find(|at| text.is_char_boundary(*at))?;
    let line = text[start..]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let short: String = line.chars().take(PASSAGE_CHARS).collect();
    Some(if short.len() < line.len() {
        format!("{short}…")
    } else {
        short
    })
}
