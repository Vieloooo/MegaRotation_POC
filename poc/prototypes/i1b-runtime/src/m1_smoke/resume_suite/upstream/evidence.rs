use std::{fs, io::Write, path::PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{FileRef, PortResult};

pub(super) struct Evidence {
    root: PathBuf,
}

impl Evidence {
    pub fn create(root: PathBuf) -> PortResult<Self> {
        fs::create_dir_all(root.join("raw"))?;
        fs::create_dir(root.join("raw/upstream"))?;
        for name in ["events", "espresso", "endpoint"] {
            fs::create_dir(root.join("raw/upstream").join(name))?;
        }
        for directory in [root.join("raw/upstream"), root.join("raw"), root.clone()] {
            fs::File::open(directory)?.sync_all()?;
        }
        Ok(Self { root })
    }

    pub fn publisher_dir(&self) -> PathBuf {
        self.root.join("raw/upstream/publisher")
    }

    pub fn json(&self, area: &str, name: &str, value: &impl Serialize) -> PortResult<FileRef> {
        self.write(area, &format!("{name}.json"), &serde_json::to_vec(value)?)
    }

    pub fn write(&self, area: &str, name: &str, bytes: &[u8]) -> PortResult<FileRef> {
        let path = format!("raw/upstream/{area}/{name}");
        let destination = self.root.join(&path);
        let mut file = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&destination)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::File::open(destination.parent().expect("upstream evidence parent"))?.sync_all()?;
        Ok(FileRef {
            path,
            sha256: digest(bytes),
        })
    }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    poc_types::hex(&Sha256::digest(bytes))
}
