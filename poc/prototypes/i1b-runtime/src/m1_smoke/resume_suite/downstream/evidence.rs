use super::super::{
    PortResult,
    api::{DeliveredBytes, FileRef},
};
use crate::m1_smoke::problem;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Component, Path, PathBuf},
};

#[derive(Clone)]
pub struct ArtifactStore {
    root: PathBuf,
}

impl ArtifactStore {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn record(&self, name: &str, data: &impl Serialize) -> PortResult<FileRef> {
        self.record_bytes(name, "json", &serde_json::to_vec(data)?)
    }

    pub(super) fn record_bytes(
        &self,
        name: &str,
        extension: &str,
        bytes: &[u8],
    ) -> PortResult<FileRef> {
        let hash = digest(bytes);
        let path = format!("rs03/{name}/{hash}.{extension}");
        let file = self.resolve(&path)?;
        let dir = file.parent().expect("RS03 artifact has a directory");
        fs::create_dir_all(dir)?;
        if file.exists() {
            if fs::read(&file)? != bytes {
                return Err(problem("conflicting immutable RS03 artifact"));
            }
        } else {
            let pending = file.with_extension("pending");
            let mut output = File::create(&pending)?;
            output.write_all(bytes)?;
            output.sync_all()?;
            fs::rename(&pending, &file)?;
            File::open(dir)?.sync_all()?;
        }
        Ok(FileRef { path, sha256: hash })
    }

    fn resolve(&self, path: &str) -> PortResult<PathBuf> {
        let path = Path::new(path);
        if path.as_os_str().is_empty()
            || !path
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err(problem("invalid RS03 artifact path"));
        }
        Ok(self.root.join(path))
    }
}

impl DeliveredBytes for ArtifactStore {
    fn read(&self, reference: &FileRef) -> PortResult<Vec<u8>> {
        let content = fs::read(self.resolve(&reference.path)?)?;
        if digest(&content) != reference.sha256 {
            return Err(problem("RS03 artifact digest mismatch"));
        }
        Ok(content)
    }
}

fn digest(bytes: &[u8]) -> String {
    batch_services::crypto::hex(Sha256::digest(bytes).as_ref())
        .trim_start_matches("0x")
        .to_owned()
}
