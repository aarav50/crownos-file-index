//! The `crownos-file-index` service of crownos-file-indexd: a search by meaning, answered
//! from the vectors the daemon keeps in memory, so that only one process loads the model.

use serde::{Deserialize, Serialize};

/// A file whose text is near the search in meaning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelatedFile {
    pub path: String,
    /// The start of the passage that matched, on one line.
    pub passage: String,
    /// How near in meaning, the cosine: about 0.5 for unrelated text, 1 for the same.
    pub score: f32,
}

crownos_ipc::protocol! {
    pub mod protocol: "crownos-file-index" {
        /// The files whose text is nearest `query` in meaning, best first.
        fn related(query: String, limit: u32) -> Vec<RelatedFile>;
    }
}
