use super::*;

struct Project {
    _files: tempfile::TempDir,
    history: tempfile::TempDir,
    workspace: Workspace,
}

impl Project {
    fn new() -> Self {
        let files = tempfile::tempdir().unwrap();
        let history = tempfile::tempdir().unwrap();
        let workspace = Workspace {
            root: files.path().canonicalize().unwrap(),
            id: 4,
        };
        Self {
            _files: files,
            history,
            workspace,
        }
    }

    fn timeline(&self) -> Timeline {
        Timeline::new(self.history.path().to_owned())
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.workspace.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.workspace.root.join(path)).unwrap()
    }

    fn save(&self, timeline: &Timeline, path: &str, before: &str, after: &str) -> String {
        let earlier: BTreeSet<_> = timeline
            .entries(&self.workspace)
            .unwrap()
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        timeline
            .override_files(
                &self.workspace,
                evidence(),
                &[workspace::Change {
                    path,
                    before,
                    after,
                }],
            )
            .unwrap();
        timeline
            .entries(&self.workspace)
            .unwrap()
            .into_iter()
            .find(|entry| !earlier.contains(&entry.id))
            .unwrap()
            .id
    }
}

fn evidence() -> Evidence {
    Evidence {
        title: "Update user handling".into(),
        prompt: "Resolve the failing test".into(),
        model: "gpt-4.1-mini".into(),
        tests: Some(Outcome {
            status: "Passed".into(),
            command: Some("npm run test".into()),
        }),
        run: None,
        affected: vec!["src/user.ts".into(), "tests/user.test.ts".into()],
    }
}

#[test]
fn captures_exact_before_after_context_and_syntax_errors_across_sessions() {
    let p = Project::new();
    p.write("src/user.ts", "export const user = ;\n");
    p.write("tests/user.test.ts", "// original tests\n");
    p.write(".env", "SECRET=local");
    p.write("node_modules/package/private.js", "// dependency");
    let id = p.save(
        &p.timeline(),
        "src/user.ts",
        "export const user = ;\n",
        "export const user = 1;\n",
    );
    let later = p.timeline();
    let entries = later.entries(&p.workspace).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].prompt.as_deref(),
        Some("Resolve the failing test")
    );
    assert_eq!(entries[0].tests.as_ref().unwrap().status, "Passed");
    assert_eq!(entries[0].affected.len(), 2);
    assert!(entries[0].metrics.errors_fixed > 0);

    p.write("tests/user.test.ts", "// edited after checkpoint\n");
    let archived = View::Snapshot {
        id: id.clone(),
        before: false,
    };
    let inspection = later.inspect(&p.workspace, &archived).unwrap();
    assert_eq!(
        inspection
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        ["src/user.ts", "tests/user.test.ts"]
    );
    assert_eq!(
        later
            .file(&p.workspace, &archived, "tests/user.test.ts")
            .unwrap()
            .after
            .as_deref(),
        Some("// original tests\n")
    );
    assert!(later.file(&p.workspace, &archived, "../other.js").is_err());
    assert_eq!(p.read("tests/user.test.ts"), "// edited after checkpoint\n");
    let diff = later
        .file(&p.workspace, &View::Change { id }, "src/user.ts")
        .unwrap();
    assert_eq!(diff.before.as_deref(), Some("export const user = ;\n"));
    assert_eq!(diff.after.as_deref(), Some("export const user = 1;\n"));
}

#[test]
fn rejects_a_stale_restore_and_keeps_a_recovery_point_for_added_and_deleted_files() {
    let p = Project::new();
    p.write("src/user.ts", "a\n");
    p.write("nested/keep.js", "keep\n");
    let timeline = p.timeline();
    let id = p.save(&timeline, "src/user.ts", "a\n", "b\n");
    fs::remove_file(p.workspace.root.join("nested/keep.js")).unwrap();
    fs::remove_dir(p.workspace.root.join("nested")).unwrap();
    p.write("src/user.ts", "move on\n");
    p.write("late.md", "uncommitted work\n");

    let initial = timeline
        .prepare(&p.workspace, &id, Recovery::Restore, false)
        .unwrap();
    assert_eq!(initial.inspection.files.len(), 3);
    assert_eq!(p.read("src/user.ts"), "move on\n");

    p.write("concurrent.ts", "new while reviewing\n");
    assert!(timeline.apply(&p.workspace, &initial.id).is_err());
    assert_eq!(p.read("late.md"), "uncommitted work\n");

    let plan = timeline
        .prepare(&p.workspace, &id, Recovery::Restore, false)
        .unwrap();
    assert_eq!(timeline.apply(&p.workspace, &plan.id).unwrap().len(), 4);
    assert_eq!(p.read("src/user.ts"), "b\n");
    assert_eq!(p.read("nested/keep.js"), "keep\n");
    assert!(!p.workspace.root.join("late.md").exists());
    let newest = timeline
        .entries(&p.workspace)
        .unwrap()
        .into_iter()
        .find(|e| matches!(e.kind, Kind::Restore))
        .unwrap();
    assert_eq!(
        timeline
            .file(
                &p.workspace,
                &View::Snapshot {
                    id: newest.id,
                    before: true
                },
                "late.md"
            )
            .unwrap()
            .after
            .as_deref(),
        Some("uncommitted work\n")
    );
}

#[test]
fn selectively_undoes_nonoverlapping_later_edits_and_stops_on_conflicts() {
    let p = Project::new();
    let old = "first\nneutral\nseparator\nlast\n";
    let new = "proposal\nneutral\nseparator\nlast\n";
    p.write("src/user.ts", old);
    let timeline = p.timeline();
    let id = p.save(&timeline, "src/user.ts", old, new);
    p.write("src/user.ts", "proposal\nneutral\nseparator\nlater edit\n");
    p.write("unrelated.ts", "keep me\n");
    let action = timeline
        .prepare(&p.workspace, &id, Recovery::Undo, false)
        .unwrap();
    let view = View::Prepared {
        id: action.id.clone(),
    };
    assert_eq!(
        timeline
            .file(&p.workspace, &view, "src/user.ts")
            .unwrap()
            .after
            .as_deref(),
        Some("first\nneutral\nseparator\nlater edit\n")
    );
    timeline.apply(&p.workspace, &action.id).unwrap();
    assert_eq!(p.read("unrelated.ts"), "keep me\n");

    p.write(
        "src/user.ts",
        "overlapping edit\nneutral\nseparator\nlater edit\n",
    );
    assert!(timeline
        .prepare(&p.workspace, &id, Recovery::Undo, false)
        .is_err());
    assert_eq!(
        p.read("src/user.ts"),
        "overlapping edit\nneutral\nseparator\nlater edit\n"
    );
}

#[test]
fn reconciles_interrupted_changes_when_the_project_reopens() {
    let p = Project::new();
    p.write("a.ts", "a");
    p.write("b.ts", "b");
    let required = BTreeSet::from(["a.ts".to_owned(), "b.ts".to_owned()]);
    let store = Store::open(p.history.path(), &p.workspace.root).unwrap();
    let before = store.capture(&p.workspace.root, &required).unwrap();
    let mut after = before.clone();
    after
        .files
        .insert("a.ts".into(), store.put("changed a").unwrap());
    after
        .files
        .insert("b.ts".into(), store.put("changed b").unwrap());
    let saved = new_entry(Kind::Override, "Interrupted change", Metrics::default());
    store
        .begin(&Checkpoint {
            entry: saved,
            before,
            after,
            edited: required.into_iter().collect(),
        })
        .unwrap();
    drop(store);
    p.write("a.ts", "changed a");
    let entries = p.timeline().entries(&p.workspace).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].interrupted);
    assert_eq!(entries[0].metrics.changed_files, 1);
    assert_eq!(p.read("b.ts"), "b");
}

#[test]
fn compares_dependency_changes_and_branches_to_a_new_folder() {
    let p = Project::new();
    let one = "{\"dependencies\":{}}\n";
    let two = "{\"dependencies\":{\"vite\":\"^8.0.0\"}}\n";
    let three = "{\"dependencies\":{\"vite\":\"^8.0.0\",\"react\":\"^19.0.0\"}}\n";
    p.write("package.json", one);
    p.write("local.js", "version 1");
    let timeline = p.timeline();
    let first = p.save(&timeline, "package.json", one, two);
    let second = p.save(&timeline, "package.json", two, three);
    let compare = timeline
        .inspect(
            &p.workspace,
            &View::Compare {
                from: first.clone(),
                to: second,
            },
        )
        .unwrap();
    assert_eq!(compare.metrics.changed_files, 1);
    assert_eq!(compare.metrics.dependencies_added, 1);
    assert_eq!(
        (compare.metrics.added_lines, compare.metrics.removed_lines),
        (1, 1)
    );

    p.write("local.js", "new");
    let parent = tempfile::tempdir().unwrap();
    let branch = timeline
        .branch(
            &p.workspace,
            &first,
            false,
            parent.path(),
            "theme-experiment",
        )
        .unwrap();
    assert_eq!(branch.files, 2);
    assert_eq!(
        fs::read_to_string(Path::new(&branch.path).join("local.js")).unwrap(),
        "version 1"
    );
    assert_eq!(p.read("local.js"), "new");
    assert!(timeline
        .branch(
            &p.workspace,
            &first,
            false,
            parent.path(),
            "theme-experiment"
        )
        .is_err());
    assert!(!valid_branch("../replacement"));
}

#[cfg(unix)]
#[test]
fn refuses_to_follow_a_symlink_when_restoring() {
    let p = Project::new();
    let outside = tempfile::tempdir().unwrap();
    p.write("src/user.ts", "one");
    let timeline = p.timeline();
    let id = p.save(&timeline, "src/user.ts", "one", "two");
    fs::remove_file(p.workspace.root.join("src/user.ts")).unwrap();
    fs::remove_dir(p.workspace.root.join("src")).unwrap();
    fs::write(outside.path().join("user.ts"), "external").unwrap();
    std::os::unix::fs::symlink(outside.path(), p.workspace.root.join("src")).unwrap();
    assert!(timeline
        .prepare(&p.workspace, &id, Recovery::Restore, false)
        .is_err());
    assert_eq!(
        fs::read_to_string(outside.path().join("user.ts")).unwrap(),
        "external"
    );
}
