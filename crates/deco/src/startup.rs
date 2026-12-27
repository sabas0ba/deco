//! Session initialization from parsed CLI flags and configuration directories.
//!
//! Separates configuration resolution and local file loading from `main` so
//! both the binary and end-to-end tests share the same startup path without
//! mutating process-global environment variables. Host inputs are passed via
//! [`Boot`].

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use deco_config::paths::{Env, Layout};
use deco_editor::Session;
use deco_keymap::binding::Platform;

use crate::cli::Cli;

/// The machine deco is starting on.
///
/// Stored as data rather than read by calls, for the same reason as
/// [`deco_config::paths::Env`]. The rules that depend on these values are then
/// the same in tests and in production. A test does not have to modify the
/// process environment, which every test thread shares and which therefore
/// cannot be modified safely.
#[derive(Debug, Clone)]
pub struct Boot {
    /// Home, `$XDG_CONFIG_HOME` and `%APPDATA%`.
    pub env: Env,
    /// Which platform's configuration directory layout applies.
    pub layout: Layout,
    /// Which platform's keybindings apply, for `key` versus `mac` and for the
    /// `isMac`-style context keys.
    pub platform: Platform,
    /// The directory that relative paths on the command line are resolved
    /// against. `None` when the working directory cannot be read, in which case a
    /// relative path is left as it was typed.
    pub cwd: Option<PathBuf>,
}

impl Boot {
    /// Reads these values from the current process.
    pub fn from_process() -> Self {
        Self {
            env: Env::from_process(),
            layout: Layout::host(),
            platform: Platform::host(),
            cwd: std::env::current_dir().ok(),
        }
    }
}

/// The session a command line asks for, with every configuration layer applied.
///
/// No file is opened here; [`open_local`] does that. It is separate because a
/// remote session fetches its files instead of reading them. Both paths use the
/// settings already resolved here.
///
/// Configuration failures are added to `session.problems` rather than stopping
/// startup. A typo in `settings.json` should be reported, but it should not
/// prevent the requested file from opening.
pub fn session(cli: &Cli, boot: &Boot, remote_settings: Option<&str>) -> Session {
    // Prefer an explicit `--workspace` on local launches; otherwise infer the
    // workspace root by walking upwards from the first requested file.
    let workspace = cli
        .workspace
        .as_deref()
        .filter(|_| cli.remote.is_none())
        .map(|dir| absolute(dir, boot.cwd.as_deref()))
        .or_else(|| {
            cli.files
                .first()
                .map(|raw| split_file_arg(raw, cli.goto, boot.cwd.as_deref()).0)
                .as_deref()
                .and_then(crate::config::workspace_root_for)
        });
    let loaded = if cli.clean {
        // `--clean` means no configuration, and that includes the remote's
        // settings.
        crate::config::LoadedConfig {
            settings: deco_config::Settings::with_defaults(),
            keybindings: None,
            snippets: Vec::new(),
            problems: Vec::new(),
        }
    } else {
        crate::config::load(
            &boot.env,
            boot.layout,
            workspace.as_deref(),
            remote_settings,
        )
    };

    let mut session = Session::new(
        loaded.settings,
        loaded.keybindings.as_deref(),
        boot.platform,
    );
    session.problems.extend(loaded.problems);
    session.snippets = loaded.snippets;
    session
}

/// Resolves and validates an explicit local `--workspace <DIR>` argument.
pub fn local_workspace(cli: &Cli, boot: &Boot) -> Result<Option<PathBuf>> {
    if cli.remote.is_some() {
        return Ok(None);
    }
    let Some(raw) = cli.workspace.as_deref() else {
        return Ok(None);
    };
    let dir = absolute(raw, boot.cwd.as_deref());
    if !dir.exists() {
        anyhow::bail!("workspace directory {} does not exist", dir.display());
    }
    if !dir.is_dir() {
        anyhow::bail!("workspace {} is not a directory", dir.display());
    }
    Ok(Some(dir))
}

/// Resolves the first command-line file argument, stripping `:line[:column]`
/// when appropriate so workspace discovery uses the actual file path.
pub fn resolved_first_file(cli: &Cli, boot: &Boot) -> Option<PathBuf> {
    if cli.remote.is_some() {
        return cli.files.first().cloned();
    }
    cli.files
        .first()
        .map(|raw| split_file_arg(raw, cli.goto, boot.cwd.as_deref()).0)
}

/// Splits a command-line file argument into `(absolute_path, optional_position)`.
///
/// With `goto: true` (`-g` / `--goto`), `file:line[:column]` always extracts
/// the cursor position. Without `-g`, a literal path that exists on disk wins;
/// otherwise `file:line[:column]` is accepted when `file` already exists.
pub fn split_file_arg(
    raw: &Path,
    goto: bool,
    cwd: Option<&Path>,
) -> (PathBuf, Option<deco_editor::Position>) {
    let literal = absolute(raw, cwd);
    if !goto && literal.exists() {
        return (literal, None);
    }
    if let Some(raw_str) = raw.to_str() {
        let (file_part, location) = deco_editor::prompt::parse_file_location(raw_str);
        if location.is_some() && !file_part.is_empty() {
            let candidate = absolute(Path::new(file_part), cwd);
            if goto || candidate.is_file() {
                return (candidate, location);
            }
        }
    }
    (literal, None)
}

/// Opens each file from the command line, reading it from this machine.
///
/// A path that does not exist yet is a new file, not an error; editors are
/// commonly used this way to create files. Any other read failure *is* an
/// error. If the editor opened an empty buffer for a file it could not read,
/// saving that buffer would truncate the file.
pub fn open_local(session: &mut Session, files: &[PathBuf], boot: &Boot) -> Result<()> {
    open_local_with_goto(session, files, false, boot)
}

/// Like [`open_local`], honouring `-g` / `--goto` `file:line[:column]` targets.
pub fn open_local_with_goto(
    session: &mut Session,
    files: &[PathBuf],
    goto: bool,
    boot: &Boot,
) -> Result<()> {
    for raw in files {
        let (path, location) = split_file_arg(raw, goto, boot.cwd.as_deref());
        if path.is_dir() {
            anyhow::bail!(
                "could not read {}: is a directory (pass `--workspace {}` to open a workspace)",
                path.display(),
                raw.display()
            );
        }
        let default = deco_tui::text_file::default_encoding(&session.settings, &path);
        let (text, encoding) = match deco_tui::text_file::read(&path, default) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (String::new(), default),
            Err(error) => {
                return Err(error).with_context(|| format!("could not read {}", path.display()))
            }
        };
        session.open(path.clone(), &text);
        session.set_encoding_of(&path, encoding);
        if let Some(at) = location {
            let clamped = session.document.buffer.clamp_position(at);
            session.view.selections = deco_editor::SelectionSet::caret(clamped);
            session
                .view
                .reveal_cursor(&session.document.buffer, &session.document.settings);
        }
    }
    Ok(())
}

/// Leaves the first of `count` freshly opened files showing.
///
/// Opening focuses each file in turn, so the last one ends up active. The first
/// file on the command line is the one shown.
pub fn focus_first(session: &mut Session, count: usize) {
    for _ in 1..count {
        session.run("workbench.action.previousEditor", None, 0);
    }
}

/// `path` against the working directory, when it is not already absolute.
///
/// Resolution is lexical because a file that does not exist yet must also
/// resolve, so `fs::canonicalize` cannot be used. If the working directory
/// cannot be read, the path is left as typed, matching deco's behaviour before
/// paths were resolved.
pub fn absolute(path: &Path, cwd: Option<&Path>) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    match cwd {
        Some(cwd) => cwd.join(path),
        None => path.to_path_buf(),
    }
}

/// What `--print-config` prints: the values the editor resolved. This is the
/// quickest way to find out why a setting is not taking effect.
///
/// Returned rather than printed so that the output can be asserted. Every value
/// read from a settings file is sanitised first, as the problem list is:
/// `--print-config` in a cloned repository prints that repository's text to the
/// terminal, and the terminal interprets control sequences in it.
pub fn config_report(session: &Session) -> String {
    use std::fmt::Write as _;

    let settings = &session.document.settings;
    let shown = deco_tui::sanitise;
    let mut out = String::new();
    let _ = writeln!(out, "theme               {}", shown(&session.theme.name));
    let _ = writeln!(
        out,
        "language            {}",
        shown(session.document.language().unwrap_or("plain text"))
    );
    let _ = writeln!(out, "editor.tabSize      {}", settings.tab_size);
    let _ = writeln!(out, "editor.insertSpaces {}", settings.insert_spaces);
    let _ = writeln!(out, "editor.wordWrap     {:?}", settings.word_wrap);
    let _ = writeln!(out, "editor.fontFamily   {}", shown(&settings.font_family));
    let _ = writeln!(out, "editor.fontSize     {}", settings.font_size);
    let _ = writeln!(out, "files.eol           {:?}", settings.eol);
    let _ = writeln!(out, "keybindings         {} bindings", session.keymap.len());
    // How extensions would be run. deco reports rather than hides a weaker
    // sandbox, so the current mode is printed here, where users look for it.
    let _ = writeln!(
        out,
        "extension sandbox   {}",
        shown(&deco_tui::extensions::sandbox_summary(&session.settings))
    );
    let _ = writeln!(
        out,
        "ai features         {}",
        if deco_tui::extensions::ai_disabled(&session.settings) {
            "disabled"
        } else {
            "enabled"
        }
    );
    for problem in &session.problems {
        let _ = writeln!(out, "problem             {}", shown(problem));
    }
    out
}
