use crate::{
    project::{self, Launch, Plan},
    workspace::{self, Change},
};
use serde_json::Value;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};
use tempfile::TempDir;

const COPY_BYTES: u64 = 1024 * 1024 * 1024;
const COPY_ENTRIES: usize = 120_000;

pub fn command(root: &Path) -> Option<Plan> {
    let make = |program: String, args: &[&str]| Plan {
        kind: "Proposal tests",
        entry: None,
        launch: Launch::Process {
            program,
            args: args.iter().map(|s| (*s).into()).collect(),
        },
    };
    if let Some(package) = workspace::read(root, "package.json", 192 * 1024)
        .ok()
        .and_then(|file| serde_json::from_str::<Value>(&file).ok())
    {
        if package["scripts"]["test"]
            .as_str()
            .is_some_and(|test| !test.trim().is_empty() && !test.contains("no test specified"))
        {
            return Some(make(
                project::package_manager(root, &package).into(),
                &["run", "test"],
            ));
        }
    }
    if root.join("Cargo.toml").is_file() {
        return Some(make("cargo".into(), &["test"]));
    }
    let python = root.join("pytest.ini").is_file()
        || python_tests(root, 0)
        || python_tests(&root.join("tests"), 5)
        || workspace::read(root, "pyproject.toml", 96 * 1024)
            .is_ok_and(|file| file.contains("[tool.pytest."));
    if python {
        let venv = if cfg!(windows) {
            ".venv/Scripts/python.exe"
        } else {
            ".venv/bin/python"
        };
        let python = root.join(venv);
        let interpreter = if python.is_file() {
            python.into_os_string().into_string().ok()?
        } else if cfg!(windows) {
            "python".into()
        } else {
            "python3".into()
        };
        return Some(make(interpreter, &["-m", "pytest"]));
    }
    None
}

fn python_tests(directory: &Path, depth: usize) -> bool {
    fs::read_dir(directory)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                return false;
            };
            if name.starts_with('.') {
                return false;
            }
            let Ok(kind) = entry.file_type() else {
                return false;
            };
            (kind.is_file()
                && name.ends_with(".py")
                && (name.starts_with("test_") || name.ends_with("_test.py")))
                || (kind.is_dir() && depth > 0 && python_tests(&entry.path(), depth - 1))
        })
}

fn skipped(path: &Path) -> bool {
    path.components().any(|part| {
        let Component::Normal(part) = part else {
            return true;
        };
        let Some(name) = part.to_str() else {
            return true;
        };
        name.starts_with(".env") && name != ".env.example"
            || matches!(
                name,
                ".git"
                    | ".hg"
                    | ".svn"
                    | ".npmrc"
                    | ".venv"
                    | "venv"
                    | ".next"
                    | ".cache"
                    | ".pytest_cache"
                    | "__pycache__"
                    | "target"
                    | "coverage"
            )
    })
}

fn error(error: std::io::Error) -> String {
    error.to_string()
}

pub fn prepare(root: &Path, edits: &[Change<'_>]) -> Result<(TempDir, PathBuf), String> {
    let temp = tempfile::Builder::new()
        .prefix("syntax-override-review-")
        .tempdir()
        .map_err(error)?;
    let destination = temp.path().canonicalize().map_err(error)?;
    let mut pending = vec![PathBuf::new()];
    let mut links = Vec::new();
    let mut count = 0;
    let mut copied_bytes = 0;
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(root.join(&folder)).map_err(error)? {
            let entry = entry.map_err(error)?;
            let child = folder.join(entry.file_name());
            if skipped(&child) || entry.path() == destination {
                continue;
            }
            count += 1;
            if count > COPY_ENTRIES {
                return Err("This project exceeds the proposal test copy limit.".into());
            }
            let kind = entry.file_type().map_err(error)?;
            let to = destination.join(&child);
            if kind.is_dir() {
                fs::create_dir(&to).map_err(error)?;
                pending.push(child);
            } else if kind.is_file() {
                let from = entry.path().canonicalize().map_err(error)?;
                if !from.starts_with(root) {
                    return Err("A project file moved outside the workspace.".into());
                }
                if copied_bytes + entry.metadata().map_err(error)?.len() > COPY_BYTES {
                    return Err("This project exceeds the 1 GiB proposal test copy limit.".into());
                }
                copied_bytes += fs::copy(from, to).map_err(error)?;
            } else if kind.is_symlink() {
                if let Ok(target) = entry.path().canonicalize() {
                    if let Ok(relative) = target.strip_prefix(root) {
                        if !relative.as_os_str().is_empty() && !skipped(relative) {
                            links.push((target.is_dir(), destination.join(relative), to));
                        }
                    }
                }
            }
        }
    }
    for (directory, target, link) in links {
        if target.exists() {
            link_copy(directory, &target, &link)?;
        }
    }
    workspace::apply(&destination, edits)?;
    Ok((temp, destination))
}

#[cfg(unix)]
fn link_copy(_directory: bool, target: &Path, link: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, link).map_err(error)
}

#[cfg(windows)]
fn link_copy(directory: bool, target: &Path, link: &Path) -> Result<(), String> {
    if directory {
        std::os::windows::fs::symlink_dir(target, link).map_err(error)
    } else {
        fs::copy(target, link).map(|_| ()).map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposes_tests_without_writing_to_the_open_project() {
        let input = tempfile::tempdir().unwrap();
        let root = input.path().canonicalize().unwrap();
        fs::write(root.join("app.js"), "original").unwrap();
        fs::write(root.join(".env"), "secret").unwrap();
        fs::write(
            root.join("package.json"),
            r#"{"packageManager":"pnpm@10.0.0","scripts":{"test":"node test.js"}}"#,
        )
        .unwrap();
        fs::write(root.join("test.js"), "tests go here").unwrap();
        assert_eq!(command(&root).unwrap().command(), "pnpm run test");
        let changes = [Change {
            path: "app.js",
            before: "original",
            after: "proposal",
        }];
        let (_copy, destination) = prepare(&root, &changes).unwrap();
        assert_eq!(fs::read_to_string(root.join("app.js")).unwrap(), "original");
        assert_eq!(
            fs::read_to_string(destination.join("app.js")).unwrap(),
            "proposal"
        );
        assert!(destination.join("test.js").is_file());
        assert!(!destination.join(".env").exists());
    }

    #[cfg(unix)]
    #[test]
    fn retargets_local_links_and_discards_external_links() {
        let input = tempfile::tempdir().unwrap();
        let external = tempfile::NamedTempFile::new().unwrap();
        let root = input.path().canonicalize().unwrap();
        fs::write(root.join("script.js"), "source").unwrap();
        std::os::unix::fs::symlink(root.join("script.js"), root.join("inside")).unwrap();
        std::os::unix::fs::symlink(external.path(), root.join("outside")).unwrap();
        let (_copy, destination) = prepare(&root, &[]).unwrap();
        assert_eq!(
            destination.join("inside").canonicalize().unwrap(),
            destination.join("script.js")
        );
        assert!(!destination.join("outside").exists());
    }
}
