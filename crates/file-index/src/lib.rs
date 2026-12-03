//! The full-text index of the files in a home folder, in one SQLite FTS5 database: each file's
//! name and, for a text file, its contents. `crownos-file-indexd` writes it, and launchers
//! read it with [`Index::open_read_only`].

mod chunk;
mod crawl;
mod database;
mod error;
mod extract;
mod filter;
pub mod meaning;
pub mod protocol;
mod query;
mod utils;

pub use chunk::{Chunk, chunks};
pub use crawl::{CrawlSummary, crawl, index_path};
pub use extract::text_contents;
pub use database::Index;
pub use error::IndexError;
pub use filter::is_skipped;
pub use query::FileHit;
pub use utils::{paths::default_database_path, throttle::Throttle};
