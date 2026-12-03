use std::{env, path::PathBuf};

use crate::IndexError;

const DATABASE_FILE: &str = "crownos/file-index.sqlite";

/// `$XDG_DATA_HOME/crownos/file-index.sqlite`, or `~/.local/share/crownos/file-index.sqlite`.
pub fn default_database_path() -> Result<PathBuf, IndexError> {
    let data_home = env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or(IndexError::NoHome)?;
    Ok(data_home.join(DATABASE_FILE))
}
