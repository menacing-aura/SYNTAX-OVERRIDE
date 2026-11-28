use crate::workspace;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Component, Path, PathBuf},
    sync::OnceLock,
    time::SystemTime,
};
use tree_sitter::{Node, Parser};

const MAX_FILES: usize = 1800;
const MAX_BYTES: u64 = 16 * 1024 * 1024;
const FILE_LIMIT: usize = 192 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    files: BTreeMap<String, (u64, Option<SystemTime>)>,
    skipped: usize,
    limited: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub revision: u64,
    pub files: Vec<RadarFile>,
    pub dependencies: Vec<Dependency>,
    pub skipped: usize,
    pub limited: bool,
}

#[derive(Clone, Serialize)]
pub struct RadarFile {
    pub path: String,
    pub symbols: Vec<Symbol>,
    pub imports: Vec<Import>,
    pub findings: Vec<Finding>,
}

#[derive(Clone, Serialize)]
pub struct Dependency {
    name: String,
    version: String,
    kind: &'static str,
}

#[derive(Clone, Serialize)]
pub struct Symbol {
    name: String,
    kind: &'static str,
    line: usize,
    #[serde(skip)]
    private: bool,
    #[serde(skip)]
    fingerprint: Option<u64>,
}

#[derive(Clone, Serialize)]
pub struct Import {
    request: String,
    line: usize,
    pub(super) target: Option<String>,
    external: bool,
}

#[derive(Clone, Serialize)]
pub struct Finding {
    kind: &'static str,
    line: usize,
    message: String,
    related: Option<Location>,
}

#[derive(Clone, Serialize)]
pub struct Location {
    path: String,
    line: usize,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Source {
    Js,
    Ts,
    Tsx,
    Python,
    Html,
    Css,
    Json,
    Text,
}

fn source(path: &str) -> Option<Source> {
    let name = path.rsplit('/').next()?;
    if matches!(name, "Makefile" | "Dockerfile" | "LICENSE" | "README") {
        return Some(Source::Text);
    }
    if name.ends_with(".min.js") || name.ends_with(".min.css") {
        return None;
    }
    Some(
        match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "js" | "jsx" | "mjs" | "cjs" => Source::Js,
            "ts" | "mts" | "cts" => Source::Ts,
            "tsx" => Source::Tsx,
            "py" | "pyi" => Source::Python,
            "html" | "htm" => Source::Html,
            "css" | "scss" => Source::Css,
            "json" => Source::Json,
            "md" | "txt" | "toml" | "yml" | "yaml" | "sh" | "rs" | "go" | "java" | "vue"
            | "svelte" | "sql" | "xml" => Source::Text,
            _ => return None,
        },
    )
}

pub fn eligible(path: &str) -> bool {
    source(path).is_some()
        && !path.rsplit('/').next().is_some_and(|name| {
            matches!(
                name,
                "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "bun.lock"
            ) || name.ends_with(".lock")
        })
}

pub fn inventory(root: &Path) -> Result<Inventory, String> {
    let mut info = Inventory {
        files: BTreeMap::new(),
        skipped: 0,
        limited: false,
    };
    let mut pending = vec![(PathBuf::new(), 0)];
    let mut bytes = 0;
    while let Some((directory, depth)) = pending.pop() {
        let entries = match fs::read_dir(root.join(&directory)) {
            Ok(entries) => entries,
            Err(error) if directory.as_os_str().is_empty() => return Err(error.to_string()),
            Err(_) => {
                info.skipped += 1;
                continue;
            }
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_unstable_by_key(|entry| entry.file_name());
        for item in entries {
            let path = directory.join(item.file_name());
            if !workspace::visible_relative(&path) {
                continue;
            }
            let Ok(kind) = item.file_type() else {
                info.skipped += 1;
                continue;
            };
            if kind.is_dir() {
                if depth < 24
                    && !matches!(
                        item.file_name().to_str(),
                        Some("dist" | "build" | "coverage" | "vendor")
                    )
                {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            let Some(name) = path.to_str().map(|s| s.replace('\\', "/")) else {
                continue;
            };
            if !eligible(&name) {
                continue;
            }
            if !kind.is_file() {
                info.skipped += 1;
                continue;
            }
            let Ok(meta) = item.metadata() else {
                info.skipped += 1;
                continue;
            };
            if info.files.len() >= MAX_FILES || bytes + meta.len() > MAX_BYTES {
                info.limited = true;
                continue;
            }
            if meta.len() > FILE_LIMIT as u64 {
                info.skipped += 1;
                continue;
            }
            bytes += meta.len();
            info.files.insert(name, (meta.len(), meta.modified().ok()));
        }
    }
    Ok(info)
}

fn nodes(root: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = root.walk();
    let mut finished = false;
    std::iter::from_fn(move || {
        if finished {
            return None;
        }
        let node = cursor.node();
        if !cursor.goto_first_child() {
            while cursor.node() != root && !cursor.goto_next_sibling() {
                cursor.goto_parent();
            }
            finished = cursor.node() == root;
        }
        Some(node)
    })
}

fn text<'a>(node: Node<'_>, code: &'a str) -> &'a str {
    code.get(node.byte_range()).unwrap_or_default()
}

fn line(node: Node<'_>) -> usize {
    node.start_position().row + 1
}

impl RadarFile {
    fn finding(
        &mut self,
        kind: &'static str,
        line: usize,
        message: String,
        related: Option<Location>,
    ) {
        if self.findings.len() < 80 {
            self.findings.push(Finding {
                kind,
                line,
                message,
                related,
            });
        }
    }

    fn todos(&mut self, comment: &str, line: usize) {
        static TASK: OnceLock<Regex> = OnceLock::new();
        let task = TASK.get_or_init(|| Regex::new(r"(?i)\b(?:TODO|FIXME)\b").unwrap());
        for (offset, row) in comment.lines().enumerate() {
            if let Some(tag) = task.find(row) {
                let message: String = row[tag.start()..]
                    .trim_end_matches("*/")
                    .trim_end_matches("-->")
                    .trim()
                    .chars()
                    .take(200)
                    .collect();
                self.finding("todo", line + offset, message, None);
            }
        }
    }

    fn import(&mut self, request: &str, line: usize) {
        let request = request.trim_matches(['"', '\'']);
        if !request.is_empty() && request.len() <= 512 && self.imports.len() < 140 {
            self.imports.push(Import {
                request: request.into(),
                line,
                target: None,
                external: false,
            });
        }
    }
}

fn body_hash(body: Node<'_>, code: &str) -> Option<u64> {
    if body.end_position().row - body.start_position().row < 2 {
        return None;
    }
    let mut hash = DefaultHasher::new();
    let mut count = 0;
    for token in nodes(body).filter(|node| node.child_count() == 0 && node.kind() != "comment") {
        text(token, code).hash(&mut hash);
        count += 1;
    }
    (count >= 22).then(|| hash.finish())
}

fn symbol(node: Node<'_>, code: &str, python: bool) -> Option<Symbol> {
    let kind = match node.kind() {
        "function_declaration" | "generator_function_declaration" | "function_definition" => {
            "function"
        }
        "class_declaration" | "class_definition" => "class",
        "method_definition" => "method",
        "interface_declaration" | "type_alias_declaration" => "type",
        "variable_declarator"
            if node.child_by_field_name("value").is_some_and(|value| {
                matches!(
                    value.kind(),
                    "arrow_function" | "function_expression" | "generator_function"
                )
            }) =>
        {
            "function"
        }
        _ => return None,
    };
    let name = node.child_by_field_name("name")?;
    if !matches!(
        name.kind(),
        "identifier" | "type_identifier" | "property_identifier"
    ) {
        return None;
    }
    let value = node.child_by_field_name("value").unwrap_or(node);
    let name_text = text(name, code);
    let mut parent = node.parent();
    let mut private = !matches!(kind, "method" | "type") && !name_text.starts_with("__");
    for _ in 0..3 {
        let Some(ancestor) = parent else {
            break;
        };
        if ancestor.kind() == "export_statement"
            || (python && matches!(ancestor.kind(), "class_definition" | "decorated_definition"))
        {
            private = false;
            break;
        }
        parent = ancestor.parent();
    }
    Some(Symbol {
        name: name_text.into(),
        kind,
        line: line(name),
        private,
        fingerprint: (kind == "function" || kind == "method")
            .then(|| {
                value
                    .child_by_field_name("body")
                    .and_then(|body| body_hash(body, code))
            })
            .flatten(),
    })
}

fn python_import(file: &mut RadarFile, node: Node<'_>, code: &str) {
    let module = node
        .child_by_field_name("module_name")
        .map(|module| text(module, code));
    let mut cursor = node.walk();
    if let Some(module) = module.filter(|module| !module.chars().all(|char| char == '.')) {
        file.import(module, line(node));
    }
    for item in node.children_by_field_name("name", &mut cursor) {
        let name = item.child_by_field_name("name").unwrap_or(item);
        match module {
            None => file.import(text(name, code), line(name)),
            Some(prefix) if prefix.chars().all(|char| char == '.') => {
                file.import(&format!("{prefix}{}", text(name, code)), line(name));
            }
            _ => (),
        }
    }
}

fn grammar(language: Source) -> Option<tree_sitter::Language> {
    Some(
        match language {
            Source::Js => tree_sitter_javascript::LANGUAGE,
            Source::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            Source::Tsx => tree_sitter_typescript::LANGUAGE_TSX,
            Source::Python => tree_sitter_python::LANGUAGE,
            _ => return None,
        }
        .into(),
    )
}

pub(crate) fn syntax_errors(path: &str, code: &str) -> usize {
    if code.trim().is_empty() {
        return 0;
    }
    let Some(language) = source(path) else {
        return 0;
    };
    if language == Source::Json {
        return usize::from(
            if path.ends_with("tsconfig.json") || path.ends_with("jsconfig.json") {
                jsonc_parser::parse_to_serde_value(code, &Default::default()).is_err()
            } else {
                serde_json::from_str::<Value>(code).is_err()
            },
        );
    }
    let Some(grammar) = grammar(language) else {
        return 0;
    };
    let mut parser = Parser::new();
    if parser.set_language(&grammar).is_err() {
        return 0;
    }
    parser.parse(code, None).map_or(0, |tree| {
        nodes(tree.root_node())
            .filter(|node| node.is_error() || node.is_missing())
            .count()
    })
}

fn parse(
    file: &mut RadarFile,
    code: &str,
    language: Source,
    references: &mut HashMap<String, usize>,
) {
    let Some(grammar) = grammar(language) else {
        return;
    };
    let mut parser = Parser::new();
    if parser.set_language(&grammar).is_err() {
        file.finding(
            "warning",
            1,
            "Could not load the syntax parser.".into(),
            None,
        );
        return;
    }
    let Some(tree) = parser.parse(code, None) else {
        file.finding("warning", 1, "Could not parse this file.".into(), None);
        return;
    };
    for node in nodes(tree.root_node()) {
        if node.is_error() || node.is_missing() {
            let message = if node.is_missing() {
                format!("Missing {}.", node.kind())
            } else {
                "Could not parse this part of the file.".into()
            };
            file.finding("error", line(node), message, None);
        }
        if node.kind() == "comment" {
            file.todos(text(node, code), line(node));
        }
        if matches!(
            node.kind(),
            "identifier"
                | "type_identifier"
                | "property_identifier"
                | "shorthand_property_identifier"
                | "shorthand_property_identifier_pattern"
        ) {
            *references.entry(text(node, code).into()).or_default() += 1;
        }
        if file.symbols.len() < 200 {
            if let Some(symbol) = symbol(node, code, language == Source::Python) {
                file.symbols.push(symbol);
            }
        }
        match node.kind() {
            "import_statement" | "export_statement" if language != Source::Python => {
                if let Some(source) = node.child_by_field_name("source") {
                    file.import(text(source, code), line(source));
                }
            }
            "import_statement" | "import_from_statement" if language == Source::Python => {
                python_import(file, node, code);
            }
            "call_expression" if language != Source::Python => {
                if node
                    .child_by_field_name("function")
                    .is_some_and(|function| matches!(text(function, code), "require" | "import"))
                {
                    if let Some(argument) = node
                        .child_by_field_name("arguments")
                        .and_then(|args| args.named_child(0))
                        .filter(|arg| arg.kind() == "string")
                    {
                        file.import(text(argument, code), line(argument));
                    }
                }
            }
            _ => (),
        }
    }
}

fn inspect_text(file: &mut RadarFile, code: &str, language: Source) {
    static MARKUP: OnceLock<Regex> = OnceLock::new();
    static CSS: OnceLock<Regex> = OnceLock::new();
    static COMMENTS: OnceLock<Regex> = OnceLock::new();
    let comments = COMMENTS.get_or_init(|| Regex::new(r"(?s)<!--.*?-->|/\*.*?\*/").unwrap());
    let expression = match language {
        Source::Html => Some(MARKUP.get_or_init(|| {
            Regex::new(r#"(?i)<(?:script|link)\b[^>]*?\b(?:src|href)\s*=\s*['"]([^'"]+)['"]"#)
                .unwrap()
        })),
        Source::Css => Some(CSS.get_or_init(|| {
            Regex::new(r#"(?i)@import\s+(?:url\(\s*)?['"]?([^'"\s);]+)"#).unwrap()
        })),
        _ => None,
    };
    let mut remaining = String::with_capacity(code.len());
    let mut pos = 0;
    let mut row = 1;
    for matched in comments.find_iter(code) {
        let prefix = &code[pos..matched.start()];
        row += prefix.bytes().filter(|&b| b == b'\n').count();
        remaining.push_str(prefix);
        file.todos(matched.as_str(), row);
        for byte in matched.as_str().bytes() {
            if byte == b'\n' {
                row += 1;
                remaining.push('\n');
            } else {
                remaining.push(' ');
            }
        }
        pos = matched.end();
    }
    remaining.push_str(&code[pos..]);
    if let Some(expression) = expression {
        let mut pos = 0;
        let mut row = 1;
        for capture in expression.captures_iter(&remaining) {
            let imported = capture.get(1).unwrap();
            row += remaining[pos..imported.start()]
                .bytes()
                .filter(|&b| b == b'\n')
                .count();
            pos = imported.start();
            file.import(imported.as_str(), row);
        }
    } else if language == Source::Text {
        for (i, row) in code.lines().enumerate() {
            if let Some(comment) = row
                .trim_start()
                .strip_prefix("//")
                .or_else(|| row.trim_start().strip_prefix('#'))
            {
                file.todos(comment, i + 1);
            }
        }
    }
    if language == Source::Json
        && !file.path.ends_with("tsconfig.json")
        && !file.path.ends_with("jsconfig.json")
    {
        if let Err(error) = serde_json::from_str::<Value>(code) {
            file.finding(
                "error",
                error.line().max(1),
                format!("Invalid JSON. {error}"),
                None,
            );
        }
    }
}

fn normalize(path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => (),
            Component::ParentDir => {
                parts.pop()?;
            }
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn local_file(path: &str, files: &HashSet<String>, python: bool) -> Option<String> {
    let path = normalize(path)?;
    if files.contains(&path) {
        return Some(path);
    }
    let extensions = if python {
        &["py", "pyi"][..]
    } else {
        &[
            "ts", "tsx", "js", "jsx", "mjs", "cjs", "mts", "cts", "json", "css", "html",
        ][..]
    };
    let index = if python { "__init__" } else { "index" };
    let base = path.strip_suffix(".js").unwrap_or(&path);
    for ext in extensions {
        for candidate in [format!("{base}.{ext}"), format!("{path}/{index}.{ext}")] {
            if files.contains(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[derive(Default)]
struct Aliases {
    base: Option<String>,
    paths: Vec<(String, Vec<String>)>,
}

impl Aliases {
    fn read(root: &Path) -> Self {
        let config = ["tsconfig.json", "jsconfig.json"]
            .into_iter()
            .find_map(|file| {
                workspace::read(root, file, FILE_LIMIT)
                    .ok()
                    .and_then(|raw| {
                        jsonc_parser::parse_to_serde_value(&raw, &Default::default())
                            .ok()
                            .flatten()
                    })
            });
        let Some(config) = config else {
            return Self::default();
        };
        let options = &config["compilerOptions"];
        let base = options["baseUrl"].as_str().and_then(normalize);
        let mut paths: Vec<_> = options["paths"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(pattern, values)| {
                (
                    pattern.clone(),
                    values
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                )
            })
            .collect();
        paths.sort_by_key(|(pattern, _)| (pattern.contains('*'), std::cmp::Reverse(pattern.len())));
        Self { base, paths }
    }

    fn resolve(&self, name: &str, files: &HashSet<String>) -> (Option<String>, bool) {
        let base = self
            .base
            .as_deref()
            .filter(|base| !base.is_empty())
            .unwrap_or(".");
        for (pattern, values) in &self.paths {
            let capture = match pattern.split_once('*') {
                Some((prefix, suffix)) => name
                    .strip_prefix(prefix)
                    .and_then(|name| name.strip_suffix(suffix)),
                None => (name == pattern).then_some(""),
            };
            if let Some(capture) = capture {
                let resolved = values.iter().find_map(|value| {
                    local_file(
                        &format!("{base}/{}", value.replace('*', capture)),
                        files,
                        false,
                    )
                });
                return (resolved, true);
            }
        }
        (
            self.base
                .as_ref()
                .and_then(|_| local_file(&format!("{base}/{name}"), files, false)),
            false,
        )
    }
}

fn resolve_import(
    path: &str,
    request: &str,
    files: &HashSet<String>,
    aliases: &Aliases,
) -> (Option<String>, bool) {
    let language = source(path);
    let parent = path
        .rsplit_once('/')
        .map_or(".", |(directory, _)| directory);
    let request = request.split(['?', '#']).next().unwrap_or(request);
    if request.is_empty() || request.contains(':') || request.starts_with("//") {
        return (None, false);
    }
    if language == Some(Source::Python) {
        let dots = request.bytes().take_while(|b| *b == b'.').count();
        let name = request[dots..].replace('.', "/");
        let path = if dots == 0 {
            name
        } else {
            format!("{parent}/{}{name}", "../".repeat(dots - 1))
        };
        return (local_file(&path, files, true), dots > 0);
    }
    match request {
        name if name.starts_with('/') => {
            (local_file(name.trim_start_matches('/'), files, false), true)
        }
        name if name.starts_with('.') || matches!(language, Some(Source::Css | Source::Html)) => {
            (local_file(&format!("{parent}/{name}"), files, false), true)
        }
        name => aliases.resolve(name, files),
    }
}

fn dependencies(root: &Path) -> Vec<Dependency> {
    let mut result = Vec::new();
    if let Some(manifest) = workspace::read(root, "package.json", FILE_LIMIT)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
    {
        for (field, kind) in [
            ("dependencies", "Runtime"),
            ("devDependencies", "Development"),
            ("peerDependencies", "Peer"),
            ("optionalDependencies", "Optional"),
        ] {
            for (name, version) in manifest[field].as_object().into_iter().flatten().take(200) {
                if let Some(version) = version.as_str() {
                    result.push(Dependency {
                        name: name.clone(),
                        version: version.into(),
                        kind,
                    });
                }
            }
        }
    }
    if let Ok(requirements) = workspace::read(root, "requirements.txt", FILE_LIMIT) {
        result.extend(
            requirements
                .lines()
                .filter_map(|requirement| python_dependency(requirement, "Python"))
                .take(200),
        );
    }
    if let Some(manifest) = workspace::read(root, "pyproject.toml", FILE_LIMIT)
        .ok()
        .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
    {
        let project = manifest.get("project");
        let list = project
            .and_then(|value| value.get("dependencies"))
            .and_then(toml::Value::as_array);
        result.extend(
            list.into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .filter_map(|requirement| python_dependency(requirement, "Python"))
                .take(200),
        );
    }
    if let Some(manifest) = workspace::read(root, "Cargo.toml", FILE_LIMIT)
        .ok()
        .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
    {
        for (field, kind) in [
            ("dependencies", "Rust"),
            ("dev-dependencies", "Rust development"),
            ("build-dependencies", "Rust build"),
        ] {
            for (name, entry) in manifest
                .get(field)
                .and_then(toml::Value::as_table)
                .into_iter()
                .flatten()
                .take(200)
            {
                let version = entry
                    .as_str()
                    .or_else(|| entry.get("version").and_then(toml::Value::as_str))
                    .or_else(|| entry.get("path").and_then(toml::Value::as_str))
                    .unwrap_or("");
                result.push(Dependency {
                    name: name.clone(),
                    version: version.into(),
                    kind,
                });
            }
        }
    }
    result
}

fn python_dependency(requirement: &str, kind: &'static str) -> Option<Dependency> {
    let line = requirement.trim();
    if !line
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
    {
        return None;
    }
    let name_end = line
        .find(|char: char| "[=<>=;~!@".contains(char) || char.is_whitespace())
        .unwrap_or(line.len());
    Some(Dependency {
        name: line[..name_end].into(),
        version: line[name_end..].trim().into(),
        kind,
    })
}

pub fn scan(root: &Path, inventory: &Inventory, revision: u64) -> Index {
    let names: HashSet<_> = inventory.files.keys().cloned().collect();
    let aliases = Aliases::read(root);
    let mut references = HashMap::new();
    let mut files = Vec::new();
    let mut skipped = inventory.skipped;
    for path in inventory.files.keys() {
        let mut file = RadarFile {
            path: path.clone(),
            symbols: Vec::new(),
            imports: Vec::new(),
            findings: Vec::new(),
        };
        if let Ok(code) = workspace::read(root, path, FILE_LIMIT) {
            match source(path) {
                Some(language @ (Source::Js | Source::Ts | Source::Tsx | Source::Python)) => {
                    parse(&mut file, &code, language, &mut references)
                }
                Some(language) => inspect_text(&mut file, &code, language),
                None => (),
            }
        } else {
            skipped += 1;
            file.finding(
                "warning",
                1,
                "Could not open this source file for analysis.".into(),
                None,
            );
        }
        files.push(file);
    }
    let mut seen = HashMap::new();
    for file in &mut files {
        let mut unresolved = Vec::new();
        for import in &mut file.imports {
            let (target, local) = resolve_import(&file.path, &import.request, &names, &aliases);
            if local && target.is_none() {
                unresolved.push((import.line, import.request.clone()));
            }
            import.external = !local && target.is_none();
            import.target = target;
        }
        for (line, request) in unresolved {
            file.finding(
                "warning",
                line,
                format!("Could not resolve {request}."),
                None,
            );
        }
        let mut findings = Vec::new();
        for symbol in &file.symbols {
            if symbol.private && references.get(&symbol.name) == Some(&1) {
                findings.push((
                    "unused",
                    symbol.line,
                    format!("Possibly unused {} {}.", symbol.kind, symbol.name),
                    None,
                ));
            }
            if let Some(signature) = symbol.fingerprint {
                let location = Location {
                    path: file.path.clone(),
                    line: symbol.line,
                };
                if let Some(original) = seen.get(&signature) {
                    findings.push((
                        "duplicate",
                        symbol.line,
                        format!("{} repeats a function body.", symbol.name),
                        Some(Clone::clone(original)),
                    ));
                } else {
                    seen.insert(signature, location);
                }
            }
        }
        for (kind, line, message, related) in findings {
            file.finding(kind, line, message, related);
        }
        file.findings.sort_by_key(|finding| finding.line);
    }
    Index {
        revision,
        files,
        dependencies: dependencies(root),
        skipped,
        limited: inventory.limited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_modules_comments_symbols_and_real_syntax_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/auth.ts"), "export function auth() { return true; }\nfunction spare() {}\n// TODO remove this stub").unwrap();
        fs::write(
            dir.path().join("src/user.ts"),
            "import { auth } from '@/auth';\nexport function user(){ return auth(); }",
        )
        .unwrap();
        fs::write(dir.path().join("src/dashboard.tsx"), "import { user } from './user.js';\nimport './missing';\nexport const dashboard = () => <div>{user()}</div>;\nconst broken = ;").unwrap();
        fs::write(dir.path().join("tsconfig.json"), r#"{/* bundler aliases */"compilerOptions":{"baseUrl":".","paths":{"@/*":["src/*"]},},}"#).unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{"dependencies":{"react":"19"}}"#,
        )
        .unwrap();
        fs::write(dir.path().join(".env"), "TOKEN=hidden").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let result = scan(&root, &inventory(&root).unwrap(), 1);
        let find = |name| result.files.iter().find(|file| file.path == name).unwrap();
        let auth = find("src/auth.ts");
        assert_eq!(auth.symbols[0].name, "auth");
        assert!(!auth.symbols[0].private);
        assert!(auth
            .findings
            .iter()
            .any(|f| f.kind == "unused" && f.message.contains("spare")));
        assert!(auth
            .findings
            .iter()
            .any(|f| f.kind == "todo" && f.line == 3));
        assert_eq!(
            find("src/user.ts").imports[0].target.as_deref(),
            Some("src/auth.ts")
        );
        let dashboard = find("src/dashboard.tsx");
        assert_eq!(dashboard.imports[0].target.as_deref(), Some("src/user.ts"));
        assert!(dashboard
            .findings
            .iter()
            .any(|finding| finding.kind == "warning" && finding.line == 2));
        assert!(dashboard
            .findings
            .iter()
            .any(|finding| finding.kind == "error" && finding.line == 4));
        assert_eq!(result.dependencies[0].name, "react");
        assert!(result.files.iter().all(|file| file.path != ".env"));
    }

    #[test]
    fn follows_python_relative_imports_web_assets_and_duplicate_bodies() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("comps")).unwrap();
        let body = "\n    x = [1, 2, 3, 4, 5]\n    y = sorted(x, reverse=True)\n    return sum(y) + max(x)\n";
        fs::write(
            dir.path().join("comps/auth.py"),
            format!("def auth():{body}"),
        )
        .unwrap();
        fs::write(
            dir.path().join("comps/user.py"),
            format!(
                "from .auth import auth\nfrom . import auth as module\n\ndef duplicate():{body}"
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("index.html"),
            r#"<link href="app.css"><script src="index.js"></script><!-- TODO clean up -->"#,
        )
        .unwrap();
        fs::write(dir.path().join("app.css"), r#"@import "./theme.css";"#).unwrap();
        fs::write(dir.path().join("theme.css"), "body { color: white; }").unwrap();
        fs::write(
            dir.path().join("index.js"),
            "console.log('FIXME is just a string')",
        )
        .unwrap();
        fs::write(
            dir.path().join("pyproject.toml"),
            "[project]\ndependencies = [\"pytest>=8\"]\n",
        )
        .unwrap();
        let root = dir.path().canonicalize().unwrap();
        let result = scan(&root, &inventory(&root).unwrap(), 1);
        let find = |path| result.files.iter().find(|file| file.path == path).unwrap();
        let user = find("comps/user.py");
        assert_eq!(user.imports.len(), 2);
        assert!(user
            .imports
            .iter()
            .all(|link| link.target.as_deref() == Some("comps/auth.py")));
        assert!(user
            .findings
            .iter()
            .any(|f| f.kind == "duplicate" && f.related.as_ref().unwrap().path == "comps/auth.py"));
        assert_eq!(find("index.html").imports.len(), 2);
        assert_eq!(
            find("app.css").imports[0].target.as_deref(),
            Some("theme.css")
        );
        assert!(find("index.js").findings.is_empty());
        assert!(result
            .dependencies
            .iter()
            .any(|dependency| dependency.name == "pytest" && dependency.version == ">=8"));
    }
}
