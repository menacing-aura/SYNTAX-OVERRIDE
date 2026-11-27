use serde::Serialize;
use std::{
    collections::HashSet,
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
        self.edit(id, |workspace| Ok(workspace.clone()))
    }

    pub fn edit<T>(
        &self,
        id: u64,
        edit: impl FnOnce(&Workspace) -> Result<T, String>,
    ) -> Result<T, String> {
        let active = self.0.lock().map_err(|_| "Workspace is unavailable.")?;
        let workspace = active
            .as_ref()
            .filter(|workspace| workspace.id == id)
            .ok_or("Open the project folder again.")?;
        edit(workspace)
    }
}

fn io_error(err: std::io::Error) -> String {
    err.to_string()
}

pub(crate) fn visible_relative(path: &Path) -> bool {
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
    let file = checked_target(root, path, expected, text)?;
    stage_text(&file, text)?
        .persist(file)
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn checked_target(root: &Path, path: &str, expected: &str, text: &str) -> Result<PathBuf, String> {
    if text.len() > MAX_TEXT_BYTES || text.as_bytes().contains(&0) {
        return Err("Only UTF-8 text under 2 MiB can be saved.".into());
    }
    let file = resolve(root, path)?;
    if read_editor(root, path)? != expected {
        return Err("The file changed on disk. Reopen it before saving.".into());
    }
    Ok(file)
}

fn stage_text(file: &Path, text: &str) -> Result<tempfile::NamedTempFile, String> {
    let parent = file.parent().ok_or("This file has no parent directory.")?;
    let mode = fs::metadata(file).map_err(io_error)?.permissions();
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    temp.write_all(text.as_bytes()).map_err(io_error)?;
    temp.as_file().set_permissions(mode).map_err(io_error)?;
    temp.as_file().sync_all().map_err(io_error)?;
    Ok(temp)
}

pub struct Change<'a> {
    pub path: &'a str,
    pub before: &'a str,
    pub after: &'a str,
}

pub fn apply(root: &Path, changes: &[Change<'_>]) -> Result<(), String> {
    let mut targets = HashSet::new();
    let mut staged = Vec::with_capacity(changes.len());
    // Validate and prepare every replacement before writing to any project path.
    for edit in changes {
        let target = checked_target(root, edit.path, edit.before, edit.after)
            .map_err(|error| format!("{}: {error}", edit.path))?;
        if !targets.insert(target.clone()) {
            return Err("Two proposed files resolve to the same path.".into());
        }
        let original = stage_text(&target, edit.before)?;
        let updated = stage_text(&target, edit.after)?;
        staged.push((target, original, updated));
    }
    let mut committed: Vec<(&Change<'_>, PathBuf, tempfile::NamedTempFile)> = Vec::new();
    for (edit, (target, original, updated)) in changes.iter().zip(staged) {
        let result = checked_target(root, edit.path, edit.before, edit.after).and_then(|current| {
            if current != target {
                return Err("The file now points to a different location.".into());
            }
            updated
                .persist(&target)
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        if let Err(error) = result {
            let mut unrestored = Vec::new();
            for (earlier, path, backup) in committed.into_iter().rev() {
                if read_editor(root, earlier.path).as_deref() != Ok(earlier.after)
                    || resolve(root, earlier.path).as_ref() != Ok(&path)
                    || backup.persist(path).is_err()
                {
                    unrestored.push(earlier.path);
                }
            }
            if unrestored.is_empty() {
                return Err(format!("Could not apply {}. {error}", edit.path));
            }
            return Err(format!(
                "Could not apply {}. Check these files after the interrupted write: {}",
                edit.path,
                unrestored.join(", ")
            ));
        }
        committed.push((edit, target, original));
    }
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

    #[test]
    fn a_stale_file_prevents_the_entire_proposal_from_applying() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::write(root.join("a.js"), "a").unwrap();
        fs::write(root.join("b.js"), "different").unwrap();
        let edits = [
            Change {
                path: "a.js",
                before: "a",
                after: "updated a",
            },
            Change {
                path: "b.js",
                before: "b",
                after: "updated b",
            },
        ];
        assert!(apply(&root, &edits).is_err());
        assert_eq!(read_editor(&root, "a.js").unwrap(), "a");
        assert_eq!(read_editor(&root, "b.js").unwrap(), "different");
        fs::write(root.join("b.js"), "b").unwrap();
        apply(&root, &edits).unwrap();
        assert_eq!(read_editor(&root, "a.js").unwrap(), "updated a");
        assert_eq!(read_editor(&root, "b.js").unwrap(), "updated b");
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
