//! Search by meaning: a worker reads each text file once and keeps a vector for each of its
//! passages, and a service answers searches from those vectors in memory. Both share one copy
//! of the model. Without the model downloaded, the daemon indexes names and words only.

mod service;
mod worker;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use anyhow::{Context, Result};
use file_embed::{DIMENSIONS, Embedder, default_model_folder};
use file_index::{Index, meaning::VectorStore};

pub struct Meaning {
    embedder: Embedder,
    store: RwLock<VectorStore>,
}

/// Loads the model and the vectors kept so far, then starts the worker and the service. `None`
/// when the model is not downloaded.
pub fn start(database: &Path, home: &Path) -> Result<Option<Arc<Meaning>>> {
    let Some(folder) = default_model_folder().filter(|folder| folder.exists()) else {
        log::info!("no model of meaning downloaded; files are found by name and words only");
        return Ok(None);
    };
    let embedder = Embedder::load(&folder).context("cannot load the model of meaning")?;
    let index = Index::open(database).context("cannot open the index for the worker")?;
    let store = load_store(&index)?;
    log::info!("{} passages known by meaning", store.len());
    let meaning = Arc::new(Meaning {
        embedder,
        store: RwLock::new(store),
    });
    let skips = skipped_folders(home);
    worker::spawn(Arc::clone(&meaning), index, skips)?;
    service::spawn(Arc::clone(&meaning), database.to_path_buf())?;
    Ok(Some(meaning))
}

fn load_store(index: &Index) -> Result<VectorStore> {
    let mut store = VectorStore::new(DIMENSIONS);
    for (passage, vector) in index.all_passages()? {
        store.insert(passage, &vector);
    }
    Ok(store)
}

/// The folders `file_index.meaning_skips` names, under the home folder.
fn skipped_folders(home: &Path) -> Vec<PathBuf> {
    use crownos_config::schema::FileIndex;
    crownos_config::load::<FileIndex>(FileIndex::SECTION)
        .meaning_skips
        .iter()
        .map(|folder| home.join(folder))
        .collect()
}
