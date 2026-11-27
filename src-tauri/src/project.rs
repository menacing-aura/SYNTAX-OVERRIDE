use crate::workspace;
use serde_json::Value;
use std::{
    env,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Process { program: String, args: Vec<String> },
    Static { directory: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub kind: &'static str,
    pub entry: Option<String>,
    pub launch: Launch,
}

impl Plan {
    pub fn command(&self) -> String {
        match &self.launch {
            Launch::Static { .. } => "Syntax Override local file server".into(),
            Launch::Process { program, args } => std::iter::once(program)
                .chain(args.iter())
                .map(|s| {
                    if s.contains(' ') {
                        format!("\"{s}\"")
                    } else {
                        s.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

fn exists(root: &Path, path: &str) -> bool {
    workspace::resolve(root, path).is_ok_and(|file| file.is_file())
}

fn first_file(root: &Path, choices: &[&str]) -> Option<String> {
    choices
        .iter()
        .find(|name| exists(root, name))
        .map(|name| (*name).into())
}

fn process(kind: &'static str, entry: Option<String>, program: &str, args: Vec<String>) -> Plan {
    Plan {
        kind,
        entry,
        launch: Launch::Process {
            program: program.into(),
            args,
        },
    }
}

fn flags(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).into()).collect()
}

pub(crate) fn package_manager(root: &Path, manifest: &Value) -> &'static str {
    let declared = manifest
        .get("packageManager")
        .and_then(Value::as_str)
        .and_then(|s| s.split_once('@'))
        .map(|(name, _)| name);
    for (manager, lock) in [
        ("pnpm", "pnpm-lock.yaml"),
        ("yarn", "yarn.lock"),
        ("bun", "bun.lock"),
        ("bun", "bun.lockb"),
        ("npm", "package-lock.json"),
    ] {
        if declared == Some(manager) {
            return manager;
        }
        if declared.is_none() && root.join(lock).is_file() {
            return manager;
        }
    }
    "npm"
}

fn package_plan(root: &Path) -> Result<Option<Plan>, String> {
    if !exists(root, "package.json") {
        return Ok(None);
    }
    let raw = workspace::read(root, "package.json", 256 * 1024)?;
    let manifest: Value =
        serde_json::from_str(&raw).map_err(|err| format!("Invalid package.json: {err}"))?;
    let scripts = manifest.get("scripts");
    let script = |name: &str| {
        scripts
            .and_then(|v| v.get(name))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
    };
    let dependency = |name: &str| {
        ["dependencies", "devDependencies", "peerDependencies"]
            .iter()
            .any(|group| manifest.get(group).and_then(|v| v.get(name)).is_some())
    };
    let next = dependency("next")
        || ["next.config.js", "next.config.mjs", "next.config.ts"]
            .iter()
            .any(|name| exists(root, name));
    let vite = dependency("vite")
        || ["vite.config.js", "vite.config.mjs", "vite.config.ts"]
            .iter()
            .any(|name| exists(root, name));
    let react = dependency("react") || dependency("react-scripts");
    let kind = if next {
        "Next.js"
    } else if vite {
        "Vite"
    } else if react {
        "React"
    } else {
        "Node.js"
    };
    let entry = if next {
        first_file(
            root,
            &[
                "app/page.tsx",
                "src/app/page.tsx",
                "pages/index.tsx",
                "app/page.js",
                "pages/index.js",
            ],
        )
    } else if vite || react {
        first_file(
            root,
            &[
                "src/App.tsx",
                "src/App.jsx",
                "src/main.tsx",
                "src/main.jsx",
                "src/main.js",
                "index.html",
            ],
        )
    } else {
        manifest
            .get("main")
            .and_then(Value::as_str)
            .filter(|name| exists(root, name))
            .map(str::to_string)
            .or_else(|| {
                first_file(
                    root,
                    &[
                        "server.js",
                        "server.mjs",
                        "index.js",
                        "main.js",
                        "app.js",
                        "index.cjs",
                    ],
                )
            })
    };
    let order = if next || vite {
        ["dev", "start", "serve"]
    } else {
        ["start", "dev", "serve"]
    };
    if let Some((name, command)) = order
        .into_iter()
        .find_map(|name| script(name).map(|value| (name, value)))
    {
        let manager = package_manager(root, &manifest);
        let mut args = flags(&["run", name]);
        let parts: Vec<_> = command.split_whitespace().collect();
        let plain = !command.contains(['&', '|', ';', '\n']);
        let host = if plain && parts.first() == Some(&"vite") && !command.contains("--host") {
            Some("--host")
        } else if plain && parts.first() == Some(&"next") && !command.contains("--hostname") {
            Some("--hostname")
        } else {
            None
        };
        if let Some(option) = host {
            if manager == "npm" {
                args.push("--".into());
            }
            args.extend(flags(&[option, "127.0.0.1"]));
        }
        return Ok(Some(process(kind, entry, manager, args)));
    }
    for (enabled, file, args) in [
        (
            next,
            "node_modules/next/dist/bin/next",
            &["dev", "--hostname", "127.0.0.1"][..],
        ),
        (
            vite,
            "node_modules/vite/bin/vite.js",
            &["--host", "127.0.0.1"][..],
        ),
        (
            react,
            "node_modules/react-scripts/bin/react-scripts.js",
            &["start"][..],
        ),
    ] {
        if enabled && root.join(file).is_file() {
            let mut command = vec![file.into()];
            command.extend(flags(args));
            return Ok(Some(process(kind, entry, "node", command)));
        }
    }
    if !(next || vite || react) {
        if let Some(entry) = entry {
            return Ok(Some(process(
                kind,
                Some(entry.clone()),
                "node",
                vec![entry],
            )));
        }
        return Ok(None);
    }
    Err(format!(
        "{kind} needs a dev, start, or serve script or its installed development tools."
    ))
}

fn python(root: &Path, entry: String) -> Plan {
    let virtual_env = if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    };
    let interpreter = if root.join(virtual_env).is_file() {
        root.join(virtual_env).to_string_lossy().into_owned()
    } else if cfg!(windows)
        || !env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .any(|dir| dir.join("python3").is_file())
    {
        "python".into()
    } else {
        "python3".into()
    };
    let code = workspace::read(root, &entry, 96 * 1024).unwrap_or_default();
    let mut args = flags(&["-u"]);
    if entry == "manage.py" {
        args.extend(flags(&[&entry, "runserver", "127.0.0.1:8000"]));
    } else if code.contains("Flask(") {
        args.extend(flags(&[
            "-m",
            "flask",
            "--app",
            &entry,
            "run",
            "--host",
            "127.0.0.1",
        ]));
    } else if code.contains("import streamlit") {
        args.extend(flags(&[
            "-m",
            "streamlit",
            "run",
            &entry,
            "--server.address=127.0.0.1",
        ]));
    } else if code.contains("FastAPI(") && (code.contains("app =") || code.contains("app=")) {
        let target = format!("{}:app", entry.trim_end_matches(".py"));
        args.extend(flags(&["-m", "uvicorn", &target, "--host", "127.0.0.1"]));
    } else {
        args.push(entry.clone());
    }
    process("Python", Some(entry), &interpreter, args)
}

pub fn detect(root: &Path) -> Result<Plan, String> {
    if let Some(plan) = package_plan(root)? {
        return Ok(plan);
    }
    if let Some(path) = first_file(
        root,
        &[
            "manage.py",
            "app.py",
            "main.py",
            "server.py",
            "run.py",
            "__main__.py",
        ],
    ) {
        return Ok(python(root, path));
    }
    if let Some(entry) = first_file(root, &["index.html", "public/index.html"]) {
        let directory = workspace::resolve(root, &entry)?
            .parent()
            .ok_or("Missing web root.")?
            .to_path_buf();
        return Ok(Plan {
            kind: "HTML/CSS/JS",
            entry: Some(entry),
            launch: Launch::Static { directory },
        });
    }
    if let Some(entry) = first_file(
        root,
        &[
            "server.js",
            "server.mjs",
            "main.js",
            "app.js",
            "index.js",
            "index.cjs",
        ],
    ) {
        return Ok(process("Node.js", Some(entry.clone()), "node", vec![entry]));
    }
    let scripts: Vec<_> = workspace::entries(root, "")?
        .into_iter()
        .filter(|file| !file.directory && file.path.ends_with(".py"))
        .collect();
    if scripts.len() == 1 {
        return Ok(python(root, scripts[0].path.clone()));
    }
    Err("No run command found. Open the folder with package.json, a Python entry point, or index.html.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn chooses_framework_commands_and_manager() {
        for (manifest, kind, command) in [
            (
                r#"{"scripts":{"dev":"vite","start":"vite preview"},"devDependencies":{"vite":"*"},"dependencies":{"react":"*"}}"#,
                "Vite",
                "npm run dev -- --host 127.0.0.1",
            ),
            (
                r#"{"packageManager":"pnpm@9.0.0","scripts":{"dev":"next dev"},"dependencies":{"next":"*"}}"#,
                "Next.js",
                "pnpm run dev --hostname 127.0.0.1",
            ),
            (
                r#"{"scripts":{"start":"react-scripts start"},"dependencies":{"react":"*"}}"#,
                "React",
                "npm run start",
            ),
            (
                r#"{"scripts":{"start":"node server.js","dev":"tsx watch server.ts"}}"#,
                "Node.js",
                "npm run start",
            ),
            (
                r#"{"scripts":{"dev":"vite --host 0.0.0.0"},"dependencies":{"vite":"*"}}"#,
                "Vite",
                "npm run dev",
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let root = directory.path().canonicalize().unwrap();
            fs::write(root.join("package.json"), manifest).unwrap();
            let plan = detect(&root).unwrap();
            assert_eq!(plan.kind, kind);
            assert_eq!(plan.command(), command);
        }
    }

    #[test]
    fn chooses_python_and_static_entry_points() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        assert!(detect(&root).is_err());
        fs::write(root.join("index.html"), "<h1>Plain</h1>").unwrap();
        assert!(matches!(
            detect(&root).unwrap().launch,
            Launch::Static { .. }
        ));
        fs::write(
            root.join("app.py"),
            "from flask import Flask\napp = Flask(__name__)\n",
        )
        .unwrap();
        let plan = detect(&root).unwrap();
        assert_eq!(plan.kind, "Python");
        assert!(plan
            .command()
            .contains("-u -m flask --app app.py run --host 127.0.0.1"));
    }

    #[test]
    fn reports_invalid_manifests_and_never_uses_a_script_as_a_shell_command() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        fs::write(root.join("package.json"), "broken").unwrap();
        assert!(detect(&root).unwrap_err().contains("Invalid package.json"));
        fs::write(
            root.join("package.json"),
            r#"{"packageManager":"unrecognized@1","scripts":{"start":"node demo.js"}} "#,
        )
        .unwrap();
        assert_eq!(detect(&root).unwrap().command(), "npm run start");
    }
}
