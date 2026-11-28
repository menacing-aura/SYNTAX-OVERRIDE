use crate::workspace;
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};
use tempfile::{NamedTempFile, TempPath};

#[derive(Clone, Debug)]
pub(super) struct Edit {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

fn location(root: &Path, relative: &str) -> Result<(PathBuf, Option<fs::Permissions>), String> {
    let path = Path::new(relative);
    if relative.is_empty() || relative.len() > 4096 || !workspace::visible_relative(path) {
        return Err("The checkpoint contains a path outside the project.".into());
    }
    let mut target = root.to_owned();
    let mut components = path.components().peekable();
    let mut mode = None;
    while let Some(part) = components.next() {
        target.push(part);
        match fs::symlink_metadata(&target) {
            Ok(meta) if components.peek().is_none() && meta.is_file() => {
                mode = Some(meta.permissions())
            }
            Ok(meta) if components.peek().is_some() && meta.is_dir() => (),
            Ok(_) => return Err(format!("{relative} now points to a different file type.")),
            Err(err) if err.kind() == ErrorKind::NotFound => (),
            Err(err) => return Err(format!("{relative}: {err}")),
        }
    }
    Ok((target, mode))
}

pub(super) fn current(root: &Path, path: &str) -> Result<Option<String>, String> {
    let (_, mode) = location(root, path)?;
    mode.map(|_| workspace::read_editor(root, path)).transpose()
}

struct Folders {
    made: Vec<PathBuf>,
    keep: bool,
}

impl Drop for Folders {
    fn drop(&mut self) {
        if !self.keep {
            for path in self.made.iter().rev() {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

impl Folders {
    fn ensure(&mut self, root: &Path, parent: &Path) -> Result<(), String> {
        let relative = parent.strip_prefix(root).map_err(|err| err.to_string())?;
        let mut path = root.to_owned();
        for part in relative.components() {
            path.push(part);
            match fs::create_dir(&path) {
                Ok(()) => self.made.push(path.clone()),
                Err(err)
                    if err.kind() == ErrorKind::AlreadyExists
                        && fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) =>
                {
                    ()
                }
                Err(err) => return Err(err.to_string()),
            }
        }
        Ok(())
    }
}

fn stage(path: &Path, text: &str, mode: Option<&fs::Permissions>) -> Result<TempPath, String> {
    if text.len() > 2 * 1024 * 1024 || text.as_bytes().contains(&0) {
        return Err("Only text files up to 2 MiB can be restored.".into());
    }
    let mut tmp = NamedTempFile::new_in(path).map_err(|err| err.to_string())?;
    tmp.write_all(text.as_bytes())
        .map_err(|err| err.to_string())?;
    if let Some(mode) = mode {
        tmp.as_file()
            .set_permissions(mode.clone())
            .map_err(|err| err.to_string())?;
    }
    tmp.as_file().sync_all().map_err(|err| err.to_string())?;
    Ok(tmp.into_temp_path())
}

fn check(root: &Path, edit: &Edit) -> Result<(), String> {
    if current(root, &edit.path)? != edit.before {
        return Err(format!(
            "{} changed since you opened this review. Prepare it again.",
            edit.path
        ));
    }
    Ok(())
}

pub(super) fn apply(root: &Path, edits: &[Edit]) -> Result<(), String> {
    let mut seen = HashSet::new();
    for edit in edits {
        if !seen.insert(&edit.path) {
            return Err("The restore includes the same path twice.".into());
        }
        check(root, edit)?;
    }

    let mut folders = Folders {
        made: Vec::new(),
        keep: false,
    };
    let mut prepared = Vec::with_capacity(edits.len());
    for edit in edits {
        let (path, mode) = location(root, &edit.path)?;
        let parent = path.parent().ok_or("The restore path has no directory.")?;
        if edit.after.is_some() {
            folders.ensure(root, parent)?;
        }
        let backup = edit
            .before
            .as_deref()
            .map(|text| stage(parent, text, mode.as_ref()))
            .transpose()?;
        let replacement = edit
            .after
            .as_deref()
            .map(|text| stage(parent, text, mode.as_ref()))
            .transpose()?;
        prepared.push((edit, path, backup, replacement));
    }

    let mut written: Vec<(&Edit, PathBuf, Option<TempPath>)> = Vec::new();
    for (edit, path, backup, replacement) in prepared {
        let result = check(root, edit).and_then(|()| match replacement {
            Some(file) if edit.before.is_none() => file
                .persist_noclobber(&path)
                .map(|_| ())
                .map_err(|err| err.to_string()),
            Some(file) => file
                .persist(&path)
                .map(|_| ())
                .map_err(|err| err.to_string()),
            None => fs::remove_file(&path).map_err(|err| err.to_string()),
        });
        if let Err(error) = result {
            let mut failed = Vec::new();
            for (old, path, backup) in written.into_iter().rev() {
                let unchanged = current(root, &old.path).is_ok_and(|text| text == old.after);
                let restored = unchanged
                    && match backup {
                        Some(file) if old.after.is_none() => file.persist_noclobber(&path).is_ok(),
                        Some(file) => file.persist(&path).is_ok(),
                        None => fs::remove_file(&path).is_ok(),
                    };
                if !restored {
                    failed.push(old.path.as_str());
                }
            }
            if failed.is_empty() {
                return Err(format!("Could not restore {}. {error}", edit.path));
            }
            return Err(format!(
                "Could not restore {}. Check these paths after the interrupted write: {}",
                edit.path,
                failed.join(", ")
            ));
        }
        written.push((edit, path, backup));
    }
    folders.keep = true;
    Ok(())
}
