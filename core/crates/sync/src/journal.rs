use std::path::Path;

use notepad_vault::fs as vault_fs;
use serde::{Deserialize, Serialize};

use crate::{remote::read_file, Result};

#[derive(Serialize, Deserialize)]
pub(crate) struct Pending {
    pub path: String,
    pub local: Option<String>,
    pub remote: Option<String>,
    pub resolution: Resolution,
    pub copy: Option<ConflictCopy>,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Resolution {
    Merge(Vec<u8>),
    KeepLocal,
    KeepRemote,
    Delete,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ConflictCopy {
    pub path: String,
    pub bytes: Vec<u8>,
}

impl Pending {
    pub fn load(path: &Path) -> Result<Option<Self>> {
        read_file(path)?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(Into::into))
            .transpose()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        Ok(vault_fs::atomic_write(path, &serde_json::to_vec(self)?)?)
    }
}
