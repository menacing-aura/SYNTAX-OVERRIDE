use super::{files, Checkpoint, Entry};
use crate::workspace;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;

const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_PROJECT: usize = 48 * 1024 * 1024;
const MAX_FILES: usize = 6000;
const MAX_RECORD: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub(super) struct Snapshot {
    pub files: BTreeMap<String, String>,
    pub limited: bool,
}

pub(super) struct Store {
    directory: PathBuf,
    _lock: File,
}

pub(super) fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn error(err: impl std::fmt::Display) -> String {
    format!("TimeShift storage: {err}")
}

pub(super) fn eligible(path: &Path) -> bool {
    workspace::visible_relative(path)
        && !path.as_os_str().is_empty()
        && path.as_os_str().len() <= 1024
        && !path.components().any(|part| {
            matches!(
                part.as_os_str().to_str(),
                Some("dist" | "build" | "coverage" | "vendor")
            )
        })
}

fn read_limit(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(error)?;
    let mut data = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(error)?;
    if data.len() > limit {
        return Err("TimeShift file exceeds its size limit.".into());
    }
    Ok(data)
}

fn write_temp(dir: &Path, value: &[u8]) -> Result<tempfile::NamedTempFile, String> {
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(error)?;
    file.write_all(value).map_err(error)?;
    file.as_file().sync_all().map_err(error)?;
    Ok(file)
}

fn unique_id(id: &str) -> Result<(), String> {
    if Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id) {
        Ok(())
    } else {
        Err("Invalid TimeShift checkpoint.".into())
    }
}

impl Store {
    pub fn open(base: &Path, root: &Path) -> Result<Self, String> {
        let directory = base.join(digest(root.as_os_str().as_encoded_bytes()));
        fs::create_dir_all(directory.join("objects")).map_err(error)?;
        fs::create_dir_all(directory.join("records")).map_err(error)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.join("history.lock"))
            .map_err(error)?;
        FileExt::lock_exclusive(&lock).map_err(error)?;
        Ok(Self {
            directory,
            _lock: lock,
        })
    }

    fn records(&self) -> PathBuf {
        self.directory.join("records")
    }

    fn record_path(&self, id: &str, ext: &str) -> PathBuf {
        self.records().join(format!("{id}.{ext}"))
    }

    pub fn begin(&self, checkpoint: &Checkpoint) -> Result<(), String> {
        unique_id(&checkpoint.entry.id)?;
        let encoded = serde_json::to_vec(checkpoint).map_err(error)?;
        if encoded.len() > MAX_RECORD {
            return Err("The TimeShift checkpoint is too large.".into());
        }
        write_temp(&self.records(), &encoded)?
            .persist_noclobber(self.record_path(&checkpoint.entry.id, "pending"))
            .map_err(error)?;
        Ok(())
    }

    pub fn finish(&self, id: &str) -> Result<(), String> {
        unique_id(id)?;
        fs::rename(
            self.record_path(id, "pending"),
            self.record_path(id, "json"),
        )
        .map_err(error)
    }

    pub fn pending_entries(&self) -> Result<Vec<Checkpoint>, String> {
        self.record_ids("pending")?
            .iter()
            .map(|id| self.load(id, "pending"))
            .collect()
    }

    pub fn discard_pending(&self, id: &str) -> Result<(), String> {
        unique_id(id)?;
        fs::remove_file(self.record_path(id, "pending")).map_err(error)
    }

    pub fn recover(&self, checkpoint: &Checkpoint) -> Result<(), String> {
        let data = serde_json::to_vec(checkpoint).map_err(error)?;
        write_temp(&self.records(), &data)?
            .persist(self.record_path(&checkpoint.entry.id, "pending"))
            .map_err(error)?;
        self.finish(&checkpoint.entry.id)
    }

    pub fn entries(&self) -> Result<Vec<Entry>, String> {
        self.record_ids("json")?
            .iter()
            .map(|id| self.checkpoint(id).map(|point| point.entry))
            .collect()
    }

    fn record_ids(&self, extension: &str) -> Result<Vec<String>, String> {
        let mut ids = Vec::new();
        for file in fs::read_dir(self.records()).map_err(error)? {
            let file = file.map_err(error)?;
            if !file.file_type().map_err(error)?.is_file()
                || file.path().extension().and_then(|ext| ext.to_str()) != Some(extension)
            {
                continue;
            }
            let name = file.file_name();
            let Some(id) = Path::new(&name).file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            unique_id(id)?;
            ids.push(id.to_owned());
        }
        Ok(ids)
    }

    fn load(&self, id: &str, extension: &str) -> Result<Checkpoint, String> {
        unique_id(id)?;
        let data = read_limit(&self.record_path(id, extension), MAX_RECORD)?;
        let checkpoint: Checkpoint = serde_json::from_slice(&data).map_err(error)?;
        if checkpoint.entry.id != id {
            return Err("The TimeShift checkpoint identity did not match.".into());
        }
        Ok(checkpoint)
    }

    pub fn checkpoint(&self, id: &str) -> Result<Checkpoint, String> {
        self.load(id, "json")
    }

    pub fn put(&self, source: &str) -> Result<String, String> {
        if source.len() > MAX_FILE || source.as_bytes().contains(&0) {
            return Err("TimeShift snapshots hold text files up to 2 MiB.".into());
        }
        let hash = digest(source.as_bytes());
        let destination = self.directory.join("objects").join(&hash);
        if !destination.is_file() {
            match write_temp(&self.directory.join("objects"), source.as_bytes())?
                .persist_noclobber(destination)
            {
                Ok(_) => (),
                Err(err) if err.error.kind() == ErrorKind::AlreadyExists => (),
                Err(err) => return Err(error(err)),
            }
        }
        Ok(hash)
    }

    pub fn text(&self, hash: &str) -> Result<String, String> {
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err("An invalid file reference was found in TimeShift.".into());
        }
        let path = self.directory.join("objects").join(hash);
        let stored = read_limit(&path, MAX_FILE)?;
        if digest(&stored) != hash {
            return Err("A TimeShift snapshot file failed its integrity check.".into());
        }
        String::from_utf8(stored).map_err(error)
    }

    pub fn capture(&self, root: &Path, required: &BTreeSet<String>) -> Result<Snapshot, String> {
        let mut snapshot = Snapshot::default();
        let mut bytes = 0;
        for path in required {
            if let Some(body) = files::current(root, path)? {
                bytes += body.len();
                snapshot.files.insert(path.clone(), self.put(&body)?);
            }
        }
        let mut directories = vec![PathBuf::new()];
        while let Some(directory) = directories.pop() {
            let entries = match fs::read_dir(root.join(&directory)) {
                Ok(entries) => entries,
                Err(err) if directory.as_os_str().is_empty() => return Err(error(err)),
                Err(_) => {
                    snapshot.limited = true;
                    continue;
                }
            };
            for entry in entries {
                let Ok(entry) = entry else {
                    snapshot.limited = true;
                    continue;
                };
                let relative = directory.join(entry.file_name());
                if !eligible(&relative)
                    || self
                        .directory
                        .parent()
                        .is_some_and(|history| entry.path().starts_with(history))
                {
                    continue;
                }
                let Ok(kind) = entry.file_type() else {
                    snapshot.limited = true;
                    continue;
                };
                if kind.is_dir() {
                    directories.push(relative);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let key = relative.to_string_lossy().replace('\\', "/");
                if required.contains(&key) {
                    continue;
                }
                if !entry
                    .path()
                    .canonicalize()
                    .is_ok_and(|path| path == root.join(&relative))
                {
                    snapshot.limited = true;
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    snapshot.limited = true;
                    continue;
                };
                if meta.len() > MAX_FILE as u64 {
                    snapshot.limited = true;
                    continue;
                }
                if snapshot.files.len() >= MAX_FILES
                    || bytes.saturating_add(meta.len() as usize) > MAX_PROJECT
                {
                    snapshot.limited = true;
                    continue;
                }
                match read_limit(&entry.path(), MAX_FILE) {
                    Ok(body) if !body.contains(&0) => {
                        if let Ok(text) = String::from_utf8(body) {
                            bytes += text.len();
                            snapshot.files.insert(key, self.put(&text)?);
                        }
                    }
                    Ok(_) => (),
                    Err(_) => snapshot.limited = true,
                }
            }
        }
        Ok(snapshot)
    }
}
