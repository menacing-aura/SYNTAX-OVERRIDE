use serde::Serialize;
use std::{
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct Workspace {
    pub id: u64,
    pub root: PathBuf,
}

#[derive(Default)]
pub struct Workspaces(Mutex<Option<Workspace>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceInfo {
    pub id: u64,
    pub name: String,
    pub files: Vec<Entry>,
}

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub directory: bool,
}

impl Workspaces {
    pub fn open(&self, root: &Path) -> Result<WorkspaceInfo, String> {
        let root = root.canonicalize().map_err(io_error)?;
        if !root.is_dir() {
            return Err("Choose a project folder.".into());
        }
        let files = entries(&root, "")?;
        let name = root
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("Workspace")
            .into();
        let mut selection = self.0.lock().map_err(|_| "Workspace is unavailable.")?;
        let id = selection.as_ref().map_or(1, |workspace| workspace.id + 1);
        *selection = Some(Workspace { id, root });
        Ok(WorkspaceInfo { id, name, files })
    }

    pub fn get(&self, id: u64) -> Result<Workspace, String> {
        self.0
            .lock()
            .map_err(|_| "Workspace is unavailable.")?
            .as_ref()
            .filter(|workspace| workspace.id == id)
            .cloned()
            .ok_or_else(|| "Open the project folder again.".into())
    }
}

fn io_error(err: std::io::Error) -> String {
    err.to_string()
}

fn visible_relative(path: &Path) -> bool {
    path.components().all(|part| {
        let Component::Normal(part) = part else {
            return false;
        };
        part.to_str().is_some_and(|name| {
            !name.starts_with('.')
                && !name.contains(['\\', ':', '\0'])
                && !matches!(name, "node_modules" | "target" | "__pycache__" | "venv")
        })
    })
}

pub fn resolve(root: &Path, relative: &str) -> Result<PathBuf, String> {
    let path = Path::new(relative);
    if relative.len() > 4096 || !visible_relative(path) {
        return Err("Choose a path inside the project.".into());
    }
    let resolved = root.join(path).canonicalize().map_err(io_error)?;
    match resolved.strip_prefix(root) {
        Ok(child) if visible_relative(child) => Ok(resolved),
        _ => Err("The path points outside the project or into a hidden folder.".into()),
    }
}

pub fn entries(root: &Path, relative: &str) -> Result<Vec<Entry>, String> {
    let directory = resolve(root, relative)?;
    let mut items = Vec::new();
    for item in fs::read_dir(directory)
        .map_err(io_error)?
        .take(1500)
        .flatten()
    {
        let name = item.file_name().to_string_lossy().into_owned();
        let path = if relative.is_empty() {
            name.clone()
        } else {
            format!("{relative}/{name}")
        };
        if let Ok(file) = resolve(root, &path) {
            if file.is_file() || file.is_dir() {
                items.push(Entry {
                    name,
                    path,
                    directory: file.is_dir(),
                });
            }
        }
    }
    items.sort_by(|a, b| {
        b.directory
            .cmp(&a.directory)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(items)
}

pub fn read(root: &Path, path: &str, limit: usize) -> Result<String, String> {
    let file = resolve(root, path)?;
    if !file.is_file() {
        return Err("Choose a text file.".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(file)
        .map_err(io_error)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > limit {
        return Err("This file is too large.".into());
    }
    if bytes.contains(&0) {
        return Err("This file is not a text file.".into());
    }
    String::from_utf8(bytes).map_err(|_| "This file is not UTF-8 text.".into())
}

pub fn read_editor(root: &Path, path: &str) -> Result<String, String> {
    read(root, path, MAX_TEXT_BYTES)
}

pub fn save(root: &Path, path: &str, expected: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT_BYTES || text.as_bytes().contains(&0) {
        return Err("Only UTF-8 text under 2 MiB can be saved.".into());
    }
    let file = resolve(root, path)?;
    if read_editor(root, path)? != expected {
        return Err("The file changed on disk. Reopen it before saving.".into());
    }
    let parent = file.parent().ok_or("This file has no parent directory.")?;
    let mode = fs::metadata(&file).map_err(io_error)?.permissions();
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    temp.write_all(text.as_bytes()).map_err(io_error)?;
    temp.as_file().set_permissions(mode).map_err(io_error)?;
    temp.as_file().sync_all().map_err(io_error)?;
    temp.persist(file).map_err(|err| err.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_only_expected_contents_in_the_selected_workspace() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::write(root.join("main.js"), "old").unwrap();
        save(&root, "main.js", "old", "new").unwrap();
        assert_eq!(read_editor(&root, "main.js").unwrap(), "new");
        assert!(save(&root, "main.js", "old", "lost update").is_err());
        assert!(read_editor(&root, "../private.txt").is_err());
        assert!(read_editor(&root, "/etc/hosts").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinks_to_hidden_or_outside_files() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::write(root.join(".env"), "key").unwrap();
        std::os::unix::fs::symlink(root.join(".env"), root.join("hidden.txt")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("outside.txt")).unwrap();
        assert!(read_editor(&root, "hidden.txt").is_err());
        assert!(read_editor(&root, "outside.txt").is_err());
    }
}
