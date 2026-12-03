use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("the file index database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("cannot create the folder of the file index at {path}: {source}")]
    CreateFolder {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("no home folder is known: HOME is not set")]
    NoHome,
}
