//! Workspace task runner (`.deco/tasks.json` / `.vscode/tasks.json`) and streaming
//! compiler problem matchers (`$rustc`, `$tsc`, `$gcc`, `$go`).
//!
//! Tasks run only on explicit user action (`workbench.action.tasks.build`,
//! `workbench.action.tasks.test`, `workbench.action.tasks.runTask`) inside an
//! integrated terminal tab. `runOptions.runOn` (such as `"folderOpen"`) is
//! intentionally ignored so opening a repository never executes commands.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use deco_core::position::{Position, Range};
use deco_editor::commands::PaletteEntry;
use deco_editor::Session;
use deco_lsp::{Diagnostic, Severity};
use serde_json::Value;

/// Whether a task invokes a shell command line or spawns an executable directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskType {
    /// Executed through `/bin/sh -c` on Unix or `cmd.exe /d /c` on Windows.
    #[default]
    Shell,
    /// Executed directly as `program` + `args` without a shell.
    Process,
}

/// Standard VS Code task group kinds recognised by deco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupKind {
    /// Build tasks (`ctrl+shift+b` / `workbench.action.tasks.build`).
    Build,
    /// Test tasks (`workbench.action.tasks.test`).
    Test,
}

/// Group membership of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskGroup {
    /// Build or test group.
    pub kind: GroupKind,
    /// Whether this task is marked `"isDefault": true` for its group.
    pub is_default: bool,
}

/// Built-in problem matchers that turn terminal lines into [`Diagnostic`]s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemMatcherKind {
    /// `$rustc`: two-line `error[E...]: ...` + `--> file:line:col` and short format.
    Rustc,
    /// `$tsc`: `file(line,col): error TS...: ...` and `file:line:col - error TS...: ...`.
    Tsc,
    /// `$gcc` / `$clang`: `file:line:col: error|warning|note: ...`.
    Gcc,
    /// `$go`: `file.go:line[:col]: ...`.
    Go,
}

impl ProblemMatcherKind {
    fn from_name(raw: &str) -> Option<Self> {
        match raw.trim() {
            "$rustc" | "rustc" => Some(Self::Rustc),
            "$tsc" | "$tsc-watch" | "tsc" => Some(Self::Tsc),
            "$gcc" | "gcc" | "$clang" | "clang" => Some(Self::Gcc),
            "$go" | "go" => Some(Self::Go),
            _ => None,
        }
    }
}

/// One parsed task definition from `tasks.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskConfig {
    /// Display name in the task picker and terminal tab.
    pub label: String,
    /// Optional description shown in the picker.
    pub detail: Option<String>,
    /// Execution mode (`shell` or `process`).
    pub kind: TaskType,
    /// Command string or executable path (with `${...}` placeholders unexpanded).
    pub command: String,
    /// Command arguments (with `${...}` placeholders unexpanded).
    pub args: Vec<String>,
    /// Optional `options.cwd` (unexpanded).
    pub cwd: Option<String>,
    /// Optional `options.env` pairs (values unexpanded).
    pub env: Vec<(String, String)>,
    /// Optional build/test group metadata.
    pub group: Option<TaskGroup>,
    /// Problem matchers attached to this task.
    pub matchers: Vec<ProblemMatcherKind>,
}

/// Result of reading a workspace's `tasks.json`.
#[derive(Debug, Default)]
pub struct LoadedTasks {
    /// Whether a `.deco/tasks.json` or `.vscode/tasks.json` file was present.
    pub found: bool,
    /// Parsed tasks in declaration order.
    pub tasks: Vec<TaskConfig>,
    /// Non-fatal parse or schema warnings.
    pub problems: Vec<String>,
}

/// Candidate `tasks.json` paths under `workspace`, highest precedence first.
pub fn workspace_tasks_candidates(workspace: &Path) -> [PathBuf; 2] {
    [
        workspace.join(".deco").join("tasks.json"),
        workspace.join(".vscode").join("tasks.json"),
    ]
}

/// Resolves the project root for task discovery from `start` by walking upwards
/// to the nearest `.deco`, `.vscode`, or `.git` marker directory (matching
/// workspace settings discovery), falling back to `start` itself.
pub fn tasks_workspace_root(start: &Path) -> PathBuf {
    let base = if start.is_dir() {
        start
    } else {
        start.parent().unwrap_or(start)
    };
    let mut current = Some(base);
    while let Some(dir) = current {
        for marker in [".deco", ".vscode", ".git"] {
            if dir.join(marker).exists() {
                return dir.to_path_buf();
            }
        }
        current = dir.parent();
    }
    base.to_path_buf()
}

/// Loads tasks from `.deco/tasks.json` or `.vscode/tasks.json` under `workspace`.
pub fn load_tasks(workspace: &Path) -> LoadedTasks {
    for candidate in workspace_tasks_candidates(workspace) {
        match std::fs::read_to_string(&candidate) {
            Ok(source) => {
                let mut loaded = parse_tasks_jsonc(&source);
                loaded.found = true;
                for problem in &mut loaded.problems {
                    *problem = format!("{}: {problem}", candidate.display());
                }
                return loaded;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return LoadedTasks {
                    found: true,
                    tasks: Vec::new(),
                    problems: vec![format!("{}: {error}", candidate.display())],
                };
            }
        }
    }
    LoadedTasks::default()
}

/// Parses a `tasks.json` document in JSONC format.
pub fn parse_tasks_jsonc(source: &str) -> LoadedTasks {
    let mut out = LoadedTasks {
        found: true,
        tasks: Vec::new(),
        problems: Vec::new(),
    };
    let root = match deco_config::parse_jsonc(source) {
        Ok(Value::Object(map)) => map,
        Ok(_) => {
            out.problems
                .push("tasks.json root must be a JSON object".to_owned());
            return out;
        }
        Err(error) => {
            out.problems.push(error.to_string());
            return out;
        }
    };

    let default_options = root.get("options").and_then(Value::as_object);
    let Some(items) = root.get("tasks").and_then(Value::as_array) else {
        return out;
    };

    let os_key = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };

    for (index, item) in items.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            out.problems
                .push(format!("task #{}: entry is not an object", index + 1));
            continue;
        };
        // Never honour `runOptions.runOn: "folderOpen"`; record a note if present so
        // the user knows automatic execution on folder open is disabled by policy.
        if obj
            .get("runOptions")
            .and_then(|opts| opts.get("runOn"))
            .and_then(Value::as_str)
            == Some("folderOpen")
        {
            out.problems.push(format!(
                "task #{}: `runOptions.runOn: \"folderOpen\"` is ignored; tasks run only on explicit request",
                index + 1
            ));
        }

        let os_override = obj.get(os_key).and_then(Value::as_object);
        let kind = match os_override
            .and_then(|o| o.get("type"))
            .or_else(|| obj.get("type"))
            .and_then(Value::as_str)
        {
            None | Some("shell") | Some("npm") | Some("cargo") => TaskType::Shell,
            Some("process") => TaskType::Process,
            Some(other) => {
                out.problems.push(format!(
                    "task #{}: unsupported task type `{other}` (expected `shell` or `process`)",
                    index + 1
                ));
                continue;
            }
        };

        let command = os_override
            .and_then(|o| o.get("command"))
            .or_else(|| obj.get("command"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        if command.is_empty() {
            out.problems
                .push(format!("task #{}: missing `command`", index + 1));
            continue;
        }

        let args = read_args(
            os_override
                .and_then(|o| o.get("args"))
                .or_else(|| obj.get("args")),
        );
        let label = obj
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| command.clone());
        let detail = obj
            .get("detail")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_owned);

        let task_options = os_override
            .and_then(|o| o.get("options"))
            .or_else(|| obj.get("options"))
            .and_then(Value::as_object);
        let cwd = task_options
            .and_then(|o| o.get("cwd"))
            .or_else(|| default_options.and_then(|o| o.get("cwd")))
            .and_then(Value::as_str)
            .map(str::to_owned);

        let mut env_map = BTreeMap::new();
        for opts in [default_options, task_options].into_iter().flatten() {
            if let Some(env_obj) = opts.get("env").and_then(Value::as_object) {
                for (k, v) in env_obj {
                    if let Some(val) = v.as_str() {
                        env_map.insert(k.clone(), val.to_owned());
                    }
                }
            }
        }

        let group = read_group(obj.get("group"));
        let matchers = read_problem_matchers(obj.get("problemMatcher"));

        out.tasks.push(TaskConfig {
            label,
            detail,
            kind,
            command,
            args,
            cwd,
            env: env_map.into_iter().collect(),
            group,
            matchers,
        });
    }

    out
}

fn read_args(value: Option<&Value>) -> Vec<String> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::String(s) => Some(s.clone()),
            Value::Object(map) => map.get("value").and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .collect()
}

fn read_group(value: Option<&Value>) -> Option<TaskGroup> {
    match value? {
        Value::String(kind) => parse_group_kind(kind).map(|kind| TaskGroup {
            kind,
            is_default: false,
        }),
        Value::Object(map) => {
            let kind = parse_group_kind(map.get("kind")?.as_str()?)?;
            let is_default = map
                .get("isDefault")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            Some(TaskGroup { kind, is_default })
        }
        _ => None,
    }
}

fn parse_group_kind(raw: &str) -> Option<GroupKind> {
    match raw.trim() {
        "build" => Some(GroupKind::Build),
        "test" => Some(GroupKind::Test),
        _ => None,
    }
}

fn read_problem_matchers(value: Option<&Value>) -> Vec<ProblemMatcherKind> {
    let mut out = Vec::new();
    match value {
        Some(Value::String(name)) => {
            if let Some(kind) = ProblemMatcherKind::from_name(name) {
                out.push(kind);
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                if let Some(name) = item.as_str() {
                    if let Some(kind) = ProblemMatcherKind::from_name(name) {
                        if !out.contains(&kind) {
                            out.push(kind);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// Values available for `${...}` substitution in `tasks.json`.
#[derive(Debug, Clone)]
pub struct VariableContext {
    /// Workspace root directory.
    pub workspace: PathBuf,
    /// Active editor file path, if any.
    pub file: Option<PathBuf>,
    /// One-based active cursor line number.
    pub line_number: u32,
}

impl VariableContext {
    /// Captures the current workspace and active document state from `session`.
    pub fn from_session(workspace: &Path, session: &Session) -> Self {
        Self {
            workspace: workspace.to_path_buf(),
            file: session.document.path.clone(),
            line_number: session.view.selections.primary().active.line + 1,
        }
    }

    /// Expands supported VS Code `${variable}` placeholders in `input`.
    pub fn expand(&self, input: &str) -> String {
        if !input.contains("${") {
            return input.to_owned();
        }
        let mut out = String::with_capacity(input.len());
        let mut rest = input;
        while let Some(open) = rest.find("${") {
            out.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            let Some(close) = after_open.find('}') else {
                out.push_str(&rest[open..]);
                return out;
            };
            let name = &after_open[..close];
            match self.lookup(name) {
                Some(replacement) => out.push_str(&replacement),
                None => {
                    out.push_str("${");
                    out.push_str(name);
                    out.push('}');
                }
            }
            rest = &after_open[close + 1..];
        }
        out.push_str(rest);
        out
    }

    fn lookup(&self, name: &str) -> Option<String> {
        let path_str = |p: Option<&Path>| {
            p.map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let file = self.file.as_deref();
        let relative = file.map(|p| p.strip_prefix(&self.workspace).unwrap_or(p));
        Some(match name {
            "workspaceFolder" => self.workspace.to_string_lossy().into_owned(),
            "workspaceFolderBasename" => self
                .workspace
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "file" => path_str(file),
            "relativeFile" => path_str(relative),
            "relativeFileDirname" => path_str(relative.and_then(Path::parent)),
            "fileBasename" => file
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "fileBasenameNoExtension" => file
                .and_then(Path::file_stem)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            "fileDirname" => path_str(file.and_then(Path::parent)),
            "fileExtname" => file
                .and_then(Path::extension)
                .map(|ext| format!(".{}", ext.to_string_lossy()))
                .unwrap_or_default(),
            "lineNumber" => self.line_number.to_string(),
            "pathSeparator" | "/" => std::path::MAIN_SEPARATOR.to_string(),
            _ => return None,
        })
    }
}

impl TaskConfig {
    /// Palette entry offered by `Tasks: Run Task` (`id` is the stringified task index).
    pub fn palette_entry(&self, index: usize) -> PaletteEntry {
        let tag = match self.group {
            Some(TaskGroup {
                kind: GroupKind::Build,
                is_default: true,
            }) => "[build: default] ",
            Some(TaskGroup {
                kind: GroupKind::Build,
                is_default: false,
            }) => "[build] ",
            Some(TaskGroup {
                kind: GroupKind::Test,
                is_default: true,
            }) => "[test: default] ",
            Some(TaskGroup {
                kind: GroupKind::Test,
                is_default: false,
            }) => "[test] ",
            None => "",
        };
        let summary = match &self.detail {
            Some(detail) => format!("{tag}{detail}"),
            None if self.args.is_empty() => format!("{tag}{}", self.command),
            None => format!("{tag}{} {}", self.command, self.args.join(" ")),
        };
        PaletteEntry::new(&index.to_string(), &self.label).with_detail(&summary)
    }

    /// Resolves placeholders and builds the PTY command, working directory, and
    /// human-readable command summary.
    pub fn to_pty_command(
        &self,
        vars: &VariableContext,
    ) -> (deco_term::pty::Command, PathBuf, String) {
        let command = vars.expand(&self.command);
        let args: Vec<String> = self.args.iter().map(|arg| vars.expand(arg)).collect();
        let cwd = match &self.cwd {
            Some(raw) => {
                let expanded = PathBuf::from(vars.expand(raw));
                if expanded.is_absolute() {
                    expanded
                } else {
                    vars.workspace.join(expanded)
                }
            }
            None => vars.workspace.clone(),
        };
        let mut env = crate::terminal::environment();
        for (key, val) in &self.env {
            env.push((OsString::from(key), OsString::from(vars.expand(val))));
        }

        let display = if args.is_empty() {
            command.clone()
        } else {
            format!("{command} {}", args.join(" "))
        };

        let pty_cmd = match self.kind {
            TaskType::Process => deco_term::pty::Command {
                program: OsString::from(&command),
                args: args.into_iter().map(OsString::from).collect(),
                cwd: Some(cwd.clone()),
                env,
            },
            TaskType::Shell => {
                let shell_line = if args.is_empty() {
                    command
                } else {
                    let mut parts = vec![shell_quote(&command)];
                    parts.extend(args.iter().map(|a| shell_quote(a)));
                    parts.join(" ")
                };
                if cfg!(windows) {
                    deco_term::pty::Command {
                        program: OsString::from("cmd.exe"),
                        args: vec![
                            OsString::from("/d"),
                            OsString::from("/c"),
                            OsString::from(shell_line),
                        ],
                        cwd: Some(cwd.clone()),
                        env,
                    }
                } else {
                    deco_term::pty::Command {
                        program: OsString::from("/bin/sh"),
                        args: vec![OsString::from("-c"), OsString::from(shell_line)],
                        cwd: Some(cwd.clone()),
                        env,
                    }
                }
            }
        };

        (pty_cmd, cwd, display)
    }
}

fn shell_quote(arg: &str) -> String {
    if !arg.is_empty()
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':' | '='))
    {
        return arg.to_owned();
    }
    if cfg!(windows) {
        format!("\"{}\"", arg.replace('"', "\\\""))
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// Selects which task a group shortcut (`ctrl+shift+b` for `Build`, or `Test`) should
/// run immediately, or returns the indices to offer in the picker when ambiguous.
pub enum GroupSelection {
    /// Run this task index immediately.
    Immediate(usize),
    /// Multiple candidates exist without a default; ask the user to choose among these indices.
    Pick(Vec<usize>),
    /// No task belongs to this group, though other tasks exist.
    FallbackAll,
    /// `tasks.json` has no tasks at all.
    Empty,
}

/// Determines how `tasks` satisfy a request for `wanted` (`Build` or `Test`).
pub fn select_for_group(tasks: &[TaskConfig], wanted: GroupKind) -> GroupSelection {
    if tasks.is_empty() {
        return GroupSelection::Empty;
    }
    let matching: Vec<usize> = tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| task.group.is_some_and(|g| g.kind == wanted))
        .map(|(idx, _)| idx)
        .collect();
    if matching.is_empty() {
        return GroupSelection::FallbackAll;
    }
    if let Some(&default_idx) = matching
        .iter()
        .find(|&&idx| tasks[idx].group.is_some_and(|g| g.is_default))
    {
        return GroupSelection::Immediate(default_idx);
    }
    if matching.len() == 1 {
        return GroupSelection::Immediate(matching[0]);
    }
    GroupSelection::Pick(matching)
}

/// Live state of a running task, scanning terminal output lines with problem matchers.
#[derive(Debug)]
pub struct RunningTask {
    label: String,
    cwd: PathBuf,
    matchers: Vec<ProblemMatcherKind>,
    line_buf: String,
    pending_rustc: Option<(Severity, Option<String>, String)>,
    diagnostics: BTreeMap<PathBuf, Vec<Diagnostic>>,
}

impl RunningTask {
    /// Prepares a problem-matching observer for `task` running in `cwd`.
    pub fn new(label: String, cwd: PathBuf, matchers: Vec<ProblemMatcherKind>) -> Self {
        Self {
            label,
            cwd,
            matchers,
            line_buf: String::new(),
            pending_rustc: None,
            diagnostics: BTreeMap::new(),
        }
    }

    /// Consumes a chunk of PTY bytes, scanning complete lines for diagnostics.
    pub fn feed(&mut self, bytes: &[u8], session: &mut Session) {
        if self.matchers.is_empty() {
            return;
        }
        let chunk = String::from_utf8_lossy(bytes);
        self.line_buf.push_str(&chunk);
        let mut updated = Vec::new();
        while let Some(newline) = self.line_buf.find('\n') {
            let raw = self.line_buf[..newline].trim_end_matches('\r').to_owned();
            self.line_buf.drain(..=newline);
            let clean = strip_ansi(&raw);
            if let Some(path) = self.scan_line(&clean) {
                if !updated.contains(&path) {
                    updated.push(path);
                }
            }
        }
        self.publish(&updated, session);
    }

    /// Flushes any trailing line when the task process exits, logs completion to Output,
    /// and returns all file paths for which this task published diagnostics.
    pub fn finish(&mut self, code: Option<i32>, session: &mut Session) -> Vec<PathBuf> {
        if !self.matchers.is_empty() && !self.line_buf.trim().is_empty() {
            let remaining = std::mem::take(&mut self.line_buf);
            let clean = strip_ansi(remaining.trim_end_matches('\r'));
            if let Some(path) = self.scan_line(&clean) {
                self.publish(&[path], session);
            }
        }
        let summary = match code {
            Some(0) => format!("Task `{}` completed (exit code 0)", self.label),
            Some(code) => format!("Task `{}` failed with exit code {code}", self.label),
            None => format!("Task `{}` finished", self.label),
        };
        session.append_output("task", &summary);
        self.diagnostics.keys().cloned().collect()
    }

    fn publish(&self, paths: &[PathBuf], session: &mut Session) {
        for path in paths {
            let Some(list) = self.diagnostics.get(path) else {
                continue;
            };
            if session.document.path.as_deref() == Some(path.as_path()) {
                session.set_diagnostics(list.clone());
            } else {
                session.set_file_diagnostics(path.clone(), list.clone());
            }
        }
    }

    fn record(&mut self, raw_file: &str, line_1: u32, col_1: u32, diag: Diagnostic) -> PathBuf {
        let candidate = Path::new(raw_file.trim());
        let path = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            normalise_joined(&self.cwd, candidate)
        };
        let line0 = line_1.saturating_sub(1);
        let col0 = col_1.saturating_sub(1);
        let range = Range::new(Position::new(line0, col0), Position::new(line0, col0 + 1));
        let entry = Diagnostic { range, ..diag };
        let list = self.diagnostics.entry(path.clone()).or_default();
        if !list.contains(&entry) {
            list.push(entry);
        }
        path
    }

    fn scan_line(&mut self, line: &str) -> Option<PathBuf> {
        let matchers = self.matchers.clone();
        for matcher in matchers {
            let matched = match matcher {
                ProblemMatcherKind::Rustc => self.match_rustc(line),
                ProblemMatcherKind::Tsc => self.match_tsc(line),
                ProblemMatcherKind::Gcc => self.match_gcc(line),
                ProblemMatcherKind::Go => self.match_go(line),
            };
            if matched.is_some() {
                return matched;
            }
        }
        None
    }

    fn match_rustc(&mut self, line: &str) -> Option<PathBuf> {
        let trimmed = line.trim_start();
        // Second line of human rustc diagnostic: `--> src/main.rs:12:5`
        if let Some(arrow_rest) = trimmed.strip_prefix("--> ") {
            if let Some((severity, code, message)) = self.pending_rustc.take() {
                if let Some((file, l, c)) = split_file_line_col(arrow_rest.trim()) {
                    return Some(self.record(
                        file,
                        l,
                        c,
                        Diagnostic {
                            range: Range::empty(Position::ZERO),
                            severity,
                            code,
                            source: Some("rustc".to_owned()),
                            message,
                        },
                    ));
                }
            }
        }
        // First line of human rustc diagnostic: `error[E0425]: msg` or `warning: msg`
        if let Some((severity, code, message)) = parse_rustc_header(trimmed) {
            self.pending_rustc = Some((severity, code, message));
            return None;
        }
        // Short format: `src/main.rs:12:5: error[E0425]: cannot find ...`
        if let Some((location, rest)) = split_colon_after_location(trimmed) {
            if let Some((file, l, c)) = split_file_line_col(location) {
                if let Some((severity, code, message)) = parse_rustc_header(rest.trim_start()) {
                    self.pending_rustc = None;
                    return Some(self.record(
                        file,
                        l,
                        c,
                        Diagnostic {
                            range: Range::empty(Position::ZERO),
                            severity,
                            code,
                            source: Some("rustc".to_owned()),
                            message,
                        },
                    ));
                }
            }
        }
        None
    }

    fn match_tsc(&mut self, line: &str) -> Option<PathBuf> {
        let trimmed = line.trim();
        // Classic tsc: `src/app.ts(12,5): error TS2322: Type ...`
        if let Some(open_paren) = trimmed.find('(') {
            let after_open = &trimmed[open_paren + 1..];
            if let Some(close_paren) = after_open.find("):") {
                let coords = &after_open[..close_paren];
                let rest = after_open[close_paren + 2..].trim_start();
                if let Some((l_str, c_str)) = coords.split_once(',') {
                    if let (Ok(l), Ok(c), Some((severity, code, message))) = (
                        l_str.trim().parse::<u32>(),
                        c_str.trim().parse::<u32>(),
                        parse_tsc_tail(rest),
                    ) {
                        let file = &trimmed[..open_paren];
                        return Some(self.record(
                            file,
                            l,
                            c,
                            Diagnostic {
                                range: Range::empty(Position::ZERO),
                                severity,
                                code,
                                source: Some("tsc".to_owned()),
                                message,
                            },
                        ));
                    }
                }
            }
        }
        // Pretty tsc: `src/app.ts:12:5 - error TS2322: Type ...`
        if let Some((left, right)) = trimmed.split_once(" - ") {
            if let (Some((file, l, c)), Some((severity, code, message))) = (
                split_file_line_col(left.trim()),
                parse_tsc_tail(right.trim()),
            ) {
                return Some(self.record(
                    file,
                    l,
                    c,
                    Diagnostic {
                        range: Range::empty(Position::ZERO),
                        severity,
                        code,
                        source: Some("tsc".to_owned()),
                        message,
                    },
                ));
            }
        }
        None
    }

    fn match_gcc(&mut self, line: &str) -> Option<PathBuf> {
        let trimmed = line.trim();
        let (location, rest) = split_colon_after_location(trimmed)?;
        let (file, l, c) = split_file_line_col(location)?;
        let rest = rest.trim_start();
        let (severity, message) = if let Some(msg) = rest.strip_prefix("fatal error:") {
            (Severity::Error, msg.trim())
        } else if let Some(msg) = rest.strip_prefix("error:") {
            (Severity::Error, msg.trim())
        } else if let Some(msg) = rest.strip_prefix("warning:") {
            (Severity::Warning, msg.trim())
        } else if let Some(msg) = rest.strip_prefix("note:") {
            (Severity::Information, msg.trim())
        } else {
            return None;
        };
        if message.is_empty() {
            return None;
        }
        Some(self.record(
            file,
            l,
            c,
            Diagnostic {
                range: Range::empty(Position::ZERO),
                severity,
                code: None,
                source: Some("gcc".to_owned()),
                message: message.to_owned(),
            },
        ))
    }

    fn match_go(&mut self, line: &str) -> Option<PathBuf> {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            return None;
        }
        let (location, rest) = split_colon_after_location(trimmed)?;
        let message = rest.trim();
        if message.is_empty() {
            return None;
        }
        let (file, l, c) = split_file_line_optional_col(location)?;
        if !file.ends_with(".go") {
            return None;
        }
        Some(self.record(
            file,
            l,
            c,
            Diagnostic {
                range: Range::empty(Position::ZERO),
                severity: Severity::Error,
                code: None,
                source: Some("go".to_owned()),
                message: message.to_owned(),
            },
        ))
    }
}

fn parse_rustc_header(text: &str) -> Option<(Severity, Option<String>, String)> {
    let (severity, after_word) = if let Some(rest) = text.strip_prefix("error") {
        (Severity::Error, rest)
    } else if let Some(rest) = text.strip_prefix("warning") {
        (Severity::Warning, rest)
    } else {
        return None;
    };
    let (code, message) = if let Some(bracketed) = after_word.strip_prefix('[') {
        let close = bracketed.find("]:")?;
        let code = bracketed[..close].trim();
        let msg = bracketed[close + 2..].trim();
        ((!code.is_empty()).then(|| code.to_owned()), msg)
    } else if let Some(msg) = after_word.strip_prefix(':') {
        (None, msg.trim())
    } else {
        return None;
    };
    if message.is_empty()
        || message.starts_with("aborting due to")
        || message.starts_with("could not compile")
    {
        return None;
    }
    Some((severity, code, message.to_owned()))
}

fn parse_tsc_tail(text: &str) -> Option<(Severity, Option<String>, String)> {
    let (severity, rest) = if let Some(r) = text.strip_prefix("error ") {
        (Severity::Error, r)
    } else if let Some(r) = text.strip_prefix("warning ") {
        (Severity::Warning, r)
    } else {
        return None;
    };
    let (code, msg) = rest.split_once(':')?;
    let code = code.trim();
    let msg = msg.trim();
    if !code.starts_with("TS") || msg.is_empty() {
        return None;
    }
    Some((severity, Some(code.to_owned()), msg.to_owned()))
}

/// Splits `file:line:col: message` into `("file:line:col", " message")`.
fn split_colon_after_location(text: &str) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let mut colons = Vec::new();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b':' {
            // Skip Windows drive colon `C:\...` at index 1.
            if idx == 1 && bytes[0].is_ascii_alphabetic() {
                continue;
            }
            colons.push(idx);
        }
    }
    // Try `file:line:col: rest` first, then `file:line: rest`.
    if colons.len() >= 3 {
        let third = colons[2];
        let between_1_2 = &text[colons[0] + 1..colons[1]];
        let between_2_3 = &text[colons[1] + 1..third];
        if between_1_2.parse::<u32>().is_ok() && between_2_3.parse::<u32>().is_ok() {
            return Some((&text[..third], &text[third + 1..]));
        }
    }
    if colons.len() >= 2 {
        let second = colons[1];
        let between_1_2 = &text[colons[0] + 1..second];
        if between_1_2.parse::<u32>().is_ok() {
            return Some((&text[..second], &text[second + 1..]));
        }
    }
    None
}

fn split_file_line_col(location: &str) -> Option<(&str, u32, u32)> {
    let (head, col_str) = location.rsplit_once(':')?;
    let (file, line_str) = head.rsplit_once(':')?;
    let line = line_str.trim().parse::<u32>().ok().filter(|&n| n > 0)?;
    let col = col_str.trim().parse::<u32>().ok().filter(|&n| n > 0)?;
    (!file.trim().is_empty()).then_some((file, line, col))
}

fn split_file_line_optional_col(location: &str) -> Option<(&str, u32, u32)> {
    if let Some(triple) = split_file_line_col(location) {
        return Some(triple);
    }
    let (file, line_str) = location.rsplit_once(':')?;
    let line = line_str.trim().parse::<u32>().ok().filter(|&n| n > 0)?;
    (!file.trim().is_empty()).then_some((file, line, 1))
}

fn normalise_joined(base: &Path, rel: &Path) -> PathBuf {
    let joined = base.join(rel);
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Strips ANSI CSI (`ESC [ ... final`) and OSC (`ESC ] ... BEL/ST`) sequences.
pub fn strip_ansi(input: &str) -> String {
    if !input.contains('\x1b') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('[') => {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\x07' {
                        break;
                    }
                    if next == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tasks_jsonc_groups_matchers_and_ignores_folder_open_autorun() {
        let loaded = parse_tasks_jsonc(
            r#"{
                // Standard VS Code tasks.json with comments and trailing commas
                "version": "2.0.0",
                "options": { "env": { "RUST_BACKTRACE": "1" } },
                "tasks": [
                    {
                        "label": "cargo check",
                        "type": "shell",
                        "command": "cargo",
                        "args": ["check", "--workspace"],
                        "group": { "kind": "build", "isDefault": true },
                        "problemMatcher": ["$rustc"],
                        "runOptions": { "runOn": "folderOpen" },
                    },
                    {
                        "label": "unit tests",
                        "type": "process",
                        "command": "cargo",
                        "args": [{ "value": "test" }],
                        "group": "test",
                        "problemMatcher": "$rustc",
                    }
                ]
            }"#,
        );
        assert_eq!(loaded.tasks.len(), 2);
        assert_eq!(loaded.tasks[0].label, "cargo check");
        assert_eq!(
            loaded.tasks[0].group,
            Some(TaskGroup {
                kind: GroupKind::Build,
                is_default: true
            })
        );
        assert_eq!(loaded.tasks[0].matchers, vec![ProblemMatcherKind::Rustc]);
        assert!(
            loaded
                .problems
                .iter()
                .any(|p| p.contains("folderOpen") && p.contains("ignored")),
            "{:?}",
            loaded.problems
        );
        assert!(matches!(
            select_for_group(&loaded.tasks, GroupKind::Build),
            GroupSelection::Immediate(0)
        ));
        assert!(matches!(
            select_for_group(&loaded.tasks, GroupKind::Test),
            GroupSelection::Immediate(1)
        ));
    }

    #[test]
    fn expands_vscode_task_variables() {
        let vars = VariableContext {
            workspace: PathBuf::from("/work/demo"),
            file: Some(PathBuf::from("/work/demo/src/lib.rs")),
            line_number: 42,
        };
        assert_eq!(
            vars.expand("${workspaceFolder} ${workspaceFolderBasename} ${relativeFile} ${fileBasenameNoExtension}:${lineNumber}"),
            "/work/demo demo src/lib.rs lib:42"
        );
    }

    #[test]
    fn problem_matchers_extract_rustc_tsc_gcc_and_go_diagnostics() {
        let mut session = Session::with_defaults();
        let cwd = PathBuf::from("/work/demo");
        session.set_workspace_root(&cwd);
        session.open(cwd.join("src/main.rs"), "fn main() {\n    missing();\n}\n");

        let mut task = RunningTask::new(
            "check".to_owned(),
            cwd.clone(),
            vec![
                ProblemMatcherKind::Rustc,
                ProblemMatcherKind::Tsc,
                ProblemMatcherKind::Gcc,
                ProblemMatcherKind::Go,
            ],
        );

        task.feed(
            b"\x1b[31merror[E0425]\x1b[0m: cannot find function `missing` in this scope\r\n  --> src/main.rs:2:5\r\n",
            &mut session,
        );
        assert_eq!(session.diagnostics.len(), 1);
        assert_eq!(session.diagnostics[0].code.as_deref(), Some("E0425"));
        assert_eq!(session.diagnostics[0].range.start, Position::new(1, 4));

        task.feed(
            b"web/app.ts(10,3): error TS2322: Type 'string' is not assignable to type 'number'.\n\
              c/util.c:7:9: warning: unused variable 'x'\n\
              cmd/main.go:15:2: undefined: runServer\n",
            &mut session,
        );
        assert_eq!(session.markers().len(), 4);
    }
}
