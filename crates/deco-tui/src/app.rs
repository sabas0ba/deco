//! The terminal event loop.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use crossterm::event::{self, Event};
use crossterm::style::{
    Attribute, Color, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use crossterm::{cursor, execute, queue, terminal};
use deco_editor::{Outcome, Session};
use deco_keymap::keys::Chord;
use deco_theme::Rgba;

use crate::keys::chord_from_event;
use crate::lsp::Lsp;
use crate::mouse::{Action, Button, Hit, Mouse};
use crate::render::{self, Frame};
use deco_editor::Click;

/// Restores the terminal when it goes out of scope.
///
/// A panic inside the event loop must not leave the terminal in raw mode on the
/// alternate screen with no echo, and with the mouse taken, so teardown runs
/// on drop rather than at the end of `run`. The release profile aborts on a
/// panic, which runs no destructor, so there a panic hook does the same
/// teardown before the process ends (see [`install_panic_hook`]).
struct TerminalGuard;

/// What the running [`TerminalGuard`] has taken and not yet given back:
/// [`NOTHING`], [`SCREEN`] (raw mode and the alternate screen) or
/// [`SCREEN_AND_MOUSE`]. The guard's drop and the panic hook both give it
/// back, and whichever runs first clears it, so the terminal is restored
/// once.
static TAKEN: AtomicU8 = AtomicU8::new(NOTHING);
const NOTHING: u8 = 0;
const SCREEN: u8 = 1;
const SCREEN_AND_MOUSE: u8 = 2;

impl TerminalGuard {
    /// Takes the terminal: raw mode, the alternate screen, and with `mouse`
    /// the mouse, whose events then reach deco rather than the terminal's own
    /// selection.
    fn enter(mouse: bool) -> Result<Self> {
        install_panic_hook();
        terminal::enable_raw_mode().context("could not put the terminal into raw mode")?;
        TAKEN.store(SCREEN, Ordering::SeqCst);
        let guard = Self;
        execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide)?;
        if mouse {
            // Recorded before the request, so a failure part-way still gives
            // the mouse back; disabling capture that was never enabled is
            // harmless.
            TAKEN.store(SCREEN_AND_MOUSE, Ordering::SeqCst);
            execute!(io::stdout(), event::EnableMouseCapture)?;
        }
        Ok(guard)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        give_back();
    }
}

/// Restores what [`TAKEN`] records, if anything, and clears it.
fn give_back() {
    let mouse = match take_record() {
        None => return,
        Some(mouse) => mouse,
    };
    // Nothing useful can be done about a failure here, and returning early
    // would skip the rest of the restoration.
    //
    // The cursor shape is restored along with the screen. `editor.cursorStyle`
    // applies only while deco is running and must not persist in the shell.
    if mouse {
        let _ = execute!(io::stdout(), event::DisableMouseCapture);
    }
    let _ = execute!(
        io::stdout(),
        cursor::SetCursorStyle::DefaultUserShape,
        cursor::Show,
        terminal::LeaveAlternateScreen
    );
    let _ = terminal::disable_raw_mode();
}

/// Clears [`TAKEN`] and returns what it recorded: `None` when nothing was
/// taken, otherwise whether the mouse was.
fn take_record() -> Option<bool> {
    match TAKEN.swap(NOTHING, Ordering::SeqCst) {
        NOTHING => None,
        taken => Some(taken == SCREEN_AND_MOUSE),
    }
}

/// Installs, once per process, a panic hook that gives the terminal back
/// before the previous hook prints the panic, so the message lands on the
/// normal screen and the shell is usable after the process aborts.
///
/// Only where a panic aborts. Where it unwinds, the guard's drop restores the
/// terminal when the event loop's thread unwinds, and a panic on another
/// thread must not take the terminal from an editor that keeps running.
fn install_panic_hook() {
    if !cfg!(panic = "abort") {
        return;
    }
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            give_back();
            previous(info);
        }));
    });
}

/// The caret shape set by `editor.cursorStyle`, or `None` to keep the
/// terminal's own shape.
///
/// Returns `None` when the user has not set the key. The terminal's caret is
/// already configured, usually as a block, and deco does not replace it with VS
/// Code's default. Setting the key, even to its default value, applies it.
///
/// Two shapes have no terminal equivalent. DECSCUSR has a bar, a block and an
/// underline, with no thin or hollow variants. `line-thin` is drawn as `line`
/// and `block-outline` as `block`, as the closest available shapes.
fn wanted_cursor_style(session: &Session) -> Option<deco_config::CursorStyle> {
    let language = session.document.language();
    let scope = session.settings.source_of("editor.cursorStyle", language)?;
    if scope == deco_config::Scope::Default {
        return None;
    }
    Some(session.document.settings.cursor_style)
}

/// The DECSCUSR shape for a style.
fn to_decscusr(style: deco_config::CursorStyle) -> cursor::SetCursorStyle {
    use deco_config::CursorStyle;
    // Always blinking, which is VS Code's `editor.cursorBlinking` default. deco
    // does not resolve that setting.
    match style {
        CursorStyle::Line | CursorStyle::LineThin => cursor::SetCursorStyle::BlinkingBar,
        CursorStyle::Block | CursorStyle::BlockOutline => cursor::SetCursorStyle::BlinkingBlock,
        CursorStyle::Underline | CursorStyle::UnderlineThin => {
            cursor::SetCursorStyle::BlinkingUnderScore
        }
    }
}

fn to_crossterm(color: Rgba) -> Color {
    Color::Rgb {
        r: color.r,
        g: color.g,
        b: color.b,
    }
}

/// Which machine the terminal's shell runs on.
enum TerminalAt {
    /// This one.
    Here,
    /// The remote machine of a remote session, through this transport
    /// command; `None` when the remote deco cannot run a terminal.
    Remote(Option<deco_remote::transport::Command>),
}

/// Starts the shell for the panel's terminal `id`, in the workspace's
/// directory.
fn start_terminal(
    session: &mut Session,
    terminals: &mut Vec<Shell>,
    at: &TerminalAt,
    root: Option<&Path>,
    (id, cols, rows): (u32, u16, u16),
) {
    match at {
        TerminalAt::Here => {}
        TerminalAt::Remote(None) => {
            session.terminal_failed(id, "the remote deco cannot run a terminal; update it");
            return;
        }
        // The remote's own shell, in the workspace the remote serves; see
        // `deco_remote::pty`.
        TerminalAt::Remote(Some(command)) => {
            match deco_remote::pty::RemotePty::spawn(command, cols, rows) {
                Ok(pty) => {
                    terminals.push(Shell {
                        id,
                        pty: Backend::Remote(pty),
                        quiet_since: None,
                        task: None,
                    });
                    session.terminal_started(id, cols, rows);
                }
                Err(error) => {
                    session.terminal_failed(id, &format!("{}: {error}", command.program));
                }
            }
            return;
        }
    }
    let mut problems = Vec::new();
    let mut command = crate::terminal::shell(&session.settings, &mut problems);
    session.problems.extend(problems);
    command.cwd = root.filter(|root| root.is_dir()).map(Path::to_path_buf);
    // A profile's own variables win over the ones every shell gets.
    let profile_env = std::mem::take(&mut command.env);
    command.env = crate::terminal::environment();
    command.env.extend(profile_env);
    match deco_term::pty::Pty::spawn(&command, deco_term::pty::Size { cols, rows }) {
        Ok(pty) => {
            terminals.push(Shell {
                id,
                pty: Backend::Here(pty),
                quiet_since: None,
                task: None,
            });
            session.terminal_started(id, cols, rows);
        }
        Err(error) => {
            let program = command.program.to_string_lossy().into_owned();
            session.terminal_failed(id, &format!("{program}: {error}"));
        }
    }
}

/// Moves bytes between every shell and the session: their output into their
/// screens, and keys and status replies to them. Returns whether a screen
/// changed.
fn pump_terminal(
    terminals: &mut Vec<Shell>,
    last_task_files: &mut Vec<PathBuf>,
    session: &mut Session,
) -> bool {
    let mut changed = false;
    terminals.retain_mut(|shell| {
        let (screen_changed, running) = pump_shell(shell, last_task_files, session);
        changed |= screen_changed;
        running
    });
    changed
}

/// [`pump_terminal`] for one shell. Returns whether its screen changed and
/// whether it is still running.
fn pump_shell(
    shell: &mut Shell,
    last_task_files: &mut Vec<PathBuf>,
    session: &mut Session,
) -> (bool, bool) {
    let mut changed = false;
    let output = shell.pty.read();
    if !output.bytes.is_empty() {
        session.terminal_output(shell.id, &output.bytes);
        if let Some(task) = shell.task.as_mut() {
            task.feed(&output.bytes, session);
        }
        changed = true;
    }
    let input = session.take_terminal_input(shell.id);
    if !input.is_empty() {
        if let Err(error) = shell.pty.write(&input) {
            session.status = Some(format!("could not write to the terminal: {error}"));
        }
    }
    // The terminal is finished when its output has ended: the shell and
    // everything it started have closed it, so nothing written is lost. The
    // Windows pseudo console keeps its output open after the program exits,
    // so there an exit is also accepted once the output has been quiet for
    // `EXIT_GRACE`, which leaves time for the last output to arrive.
    let code = shell.pty.exit_code();
    let quiet_since = if output.bytes.is_empty() {
        *shell.quiet_since.get_or_insert_with(Instant::now)
    } else {
        shell.quiet_since = None;
        Instant::now()
    };
    if output.ended || (code.is_some() && quiet_since.elapsed() >= EXIT_GRACE) {
        // The output can end a moment before the shell can be reaped. All of
        // it has arrived, so waiting here for the exit code loses nothing.
        let mut code = code;
        for _ in 0..20 {
            if code.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
            code = shell.pty.exit_code();
        }
        if let Some(mut task) = shell.task.take() {
            for path in task.finish(code, session) {
                if !last_task_files.contains(&path) {
                    last_task_files.push(path);
                }
            }
        }
        session.terminal_exited(shell.id, code);
        return (true, false);
    }
    (changed, true)
}

/// How long a shell that has exited may stay quiet before its terminal is
/// treated as finished, when its output does not end on its own.
const EXIT_GRACE: Duration = Duration::from_millis(500);

/// A shell's pseudo-terminal and when its output last went quiet.
struct Shell {
    /// The session's number for the terminal it runs in.
    id: u32,
    pty: Backend,
    quiet_since: Option<Instant>,
    /// Optional task problem-matcher observer when this PTY executes a workspace task.
    task: Option<crate::tasks::RunningTask>,
}

/// A pseudo-terminal here or on the remote machine, driven the same way.
enum Backend {
    Here(deco_term::pty::Pty),
    Remote(deco_remote::pty::RemotePty),
}

impl Backend {
    fn read(&mut self) -> deco_term::pty::Output {
        match self {
            Self::Here(pty) => pty.read(),
            Self::Remote(pty) => {
                let output = pty.read();
                deco_term::pty::Output {
                    bytes: output.bytes,
                    ended: output.ended,
                }
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Self::Here(pty) => pty.write(bytes),
            Self::Remote(pty) => pty.write(bytes),
        }
    }

    fn resize(&mut self, size: deco_term::pty::Size) -> std::io::Result<()> {
        match self {
            Self::Here(pty) => pty.resize(size),
            Self::Remote(pty) => pty.resize(size.cols, size.rows),
        }
    }

    fn exit_code(&mut self) -> Option<i32> {
        match self {
            Self::Here(pty) => pty.exit_code(),
            Self::Remote(pty) => pty.exit_code(),
        }
    }
}

/// Whether the program in the shown terminal asked for mouse events and
/// receives this one. Shift keeps the mouse for the editor, so text can still
/// be selected over a program that took it, as in xterm.
fn program_wants_mouse(session: &Session, event: Mouse) -> bool {
    !event.shift
        && session.terminal().is_some_and(|terminal| {
            terminal.exited().is_none()
                && terminal.screen().modes().mouse != deco_term::screen::MouseTracking::Off
        })
}

/// Passes a new panel size on to every shell.
fn fit_terminal(terminals: &mut [Shell], session: &mut Session) {
    for (id, cols, rows) in session.fit_terminal() {
        if let Some(shell) = terminals.iter_mut().find(|shell| shell.id == id) {
            let _ = shell.pty.resize(deco_term::pty::Size { cols, rows });
        }
    }
}

/// Writes a frame to the terminal.
fn paint(out: &mut impl Write, frame: &Frame, style: Option<cursor::SetCursorStyle>) -> Result<()> {
    queue!(out, cursor::Hide, cursor::MoveTo(0, 0))?;
    for (row_index, row) in frame.rows.iter().enumerate() {
        queue!(out, cursor::MoveTo(0, row_index as u16))?;
        for span in &row.spans {
            queue!(
                out,
                SetForegroundColor(to_crossterm(span.fg)),
                SetBackgroundColor(to_crossterm(span.bg))
            )?;
            if span.italic {
                queue!(out, SetAttribute(Attribute::Italic))?;
            }
            // All text is made printable before it reaches the terminal. The renderer
            // already substitutes document text. This covers everything else, such as
            // a file name containing an escape byte or a search result containing a
            // line from another file. A terminal interprets what is written to it, and
            // `\x1b]52;c;…` writes the clipboard.
            out.write_all(render::sanitise(&span.text).as_bytes())?;
            if span.italic {
                queue!(out, SetAttribute(Attribute::NoItalic))?;
            }
        }
        queue!(out, ResetColor)?;
    }
    if let Some((x, y)) = frame.cursor {
        if let Some(style) = style {
            queue!(out, style)?;
        }
        queue!(out, cursor::MoveTo(x, y), cursor::Show)?;
    }
    out.flush()?;
    Ok(())
}

/// Whether `files.autoSave: "afterDelay"` is due.
///
/// A pure function of its three inputs, so the rule is testable without a terminal
/// and without waiting for the delay.
///
/// The frontend owns the clock. `deco-editor` receives `now_ms` per keystroke and
/// has no timer, which keeps every command deterministic under test. The idle timer
/// therefore lives in the event loop. The same poll that receives language server
/// diagnostics also detects that the delay has passed.
fn auto_save_due(settings: &deco_config::EditorSettings, idle_ms: u64, dirty: bool) -> bool {
    dirty
        && settings.auto_save == deco_config::AutoSave::AfterDelay
        && idle_ms >= settings.auto_save_delay
}

/// Runs the editor until the user quits.
pub fn run(session: &mut Session, path: Option<PathBuf>) -> Result<()> {
    run_with(session, path, None, None)
}

/// The remote's matches as palette entries, minus what `files.exclude` hides.
///
/// The server applies its own skip list (`.git`, `node_modules`, `target`) and
/// does not know the user's settings, so the remaining filtering happens here.
/// A `files.exclude` pattern can therefore make a search report fewer matches
/// than the server counted. The count shown is the count after filtering, which
/// matches what is on screen.
fn remote_matches(
    found: &deco_remote::Search,
    settings: &deco_config::Settings,
) -> Vec<deco_editor::commands::PaletteEntry> {
    found
        .matches
        .iter()
        .filter(|entry| !crate::files::excluded_by_settings(settings, &entry.path))
        .map(|entry| {
            deco_editor::commands::PaletteEntry::at(
                // The id is the path requested from the server when the entry
                // is opened. In a remote session it is relative to the workspace.
                &entry.path,
                &format!("{}:{}: {}", entry.path, entry.line + 1, entry.text),
                deco_core::position::Position::new(entry.line, entry.character),
            )
        })
        .collect()
}

/// The distinct files a set of matches named, in the order they first appeared.
///
/// A search reports one entry per *match*, but a file with many matches is
/// opened once and gets one transaction. Deduplication is done in place rather
/// than through a set to keep the search order. That order determines the order
/// in which files are opened, and therefore the tab order.
fn matched_paths(matches: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for path in matches {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

/// A session whose files live on another machine.
///
/// Holds what the editor needs in addition to the connection. Language servers
/// are also started on the remote machine, which requires the transport and the
/// directory the remote side is serving.
pub struct RemoteSession {
    /// The connection files are read and written through.
    pub client: deco_remote::Client,
    /// A separate connection owned by the source-control worker.
    ///
    /// Optional for compatibility with an older remote server that does not
    /// advertise the SCM methods yet.
    pub scm: Option<deco_remote::Client>,
    /// Where language servers run, which is the same machine.
    pub location: crate::lsp::Location,
    /// The transport command that runs a terminal on the remote machine, or
    /// `None` when the remote deco is too old to run one.
    pub terminal: Option<deco_remote::transport::Command>,
}

/// The editor, optionally against a remote workspace.
///
/// When `remote` is present, every file the session reads and writes is on the
/// remote machine. This is a session mode rather than a per-document property.
/// deco does not open local and remote files in one window, because mixing them
/// would make every path ambiguous.
///
/// Language servers and project search both run on the machine that holds the
/// files, because only that machine can read them.
pub fn run_with(
    session: &mut Session,
    path: Option<PathBuf>,
    workspace: Option<PathBuf>,
    remote: Option<RemoteSession>,
) -> Result<()> {
    // `deco.mouse: false` leaves the mouse to the terminal, for selecting
    // text with it as in any other program.
    let mouse = session
        .settings
        .get_bool("deco.mouse", None)
        .unwrap_or(true);
    let _guard = TerminalGuard::enter(mouse)?;
    let started = Instant::now();
    let mut out = io::stdout();

    let size = terminal::size().unwrap_or((80, 24));
    let mut driver = Driver::start(
        session,
        Options {
            started_with: path,
            workspace,
            remote,
            size,
            ..Options::default()
        },
    );

    loop {
        if driver.needs_redraw() {
            let frame = driver.frame(session);
            paint(
                &mut out,
                &frame,
                wanted_cursor_style(session).map(to_decscusr),
            )?;
        }
        if let Some(sequence) = driver.terminal_output(session) {
            out.write_all(sequence.as_bytes())?;
            out.flush()?;
        }

        // Wait with a timeout rather than blocking on `event::read`, so language
        // server diagnostics arrive while the user is idle instead of on the next
        // keystroke. The interval is short enough for results to appear promptly
        // and long enough that an idle editor does not busy-loop.
        if !event::poll(driver.poll_interval())? {
            driver.idle(session, elapsed_ms(started))?;
            continue;
        }
        driver.poll(session, elapsed_ms(started));

        match event::read()? {
            Event::Key(key) => {
                let Some(chord) = chord_from_event(key) else {
                    continue;
                };
                if driver.key(session, chord, elapsed_ms(started))? == Flow::Quit {
                    break;
                }
            }
            Event::Resize(width, height) => driver.resize(session, width, height),
            Event::Mouse(event) => {
                let event = crate::keys::mouse_from_event(event);
                let flow = driver.mouse(session, event, elapsed_ms(started))?;
                if flow == Flow::Quit {
                    break;
                }
            }
            _ => {}
        }
    }

    // Shut down before the terminal guard restores the screen, so the editor
    // stays visible while a slow server stops.
    driver.shutdown();
    Ok(())
}

/// Milliseconds since the editor started, which is the monotonic clock the core
/// uses for undo grouping and the auto-save delay.
fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

/// Whether the loop should keep going after a keystroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Carry on.
    Continue,
    /// The user asked to quit.
    Quit,
}

/// Everything a [`Driver`] needs that it cannot work out from the session.
///
/// The values read from the process by default (the home directory, the
/// extension directories and the terminal size) are fields rather than calls
/// inside the loop. A test can then use a temporary home directory instead of
/// the test runner's.
pub struct Options {
    /// The file deco was started with. Relative paths and the language server's
    /// workspace root are resolved against its directory when `workspace` is unset.
    pub started_with: Option<PathBuf>,
    /// Explicit workspace root directory (`--workspace <DIR>`), overriding the
    /// directory inferred from `started_with`.
    pub workspace: Option<PathBuf>,
    /// Present when every file this session reads and writes is on another
    /// machine. It also determines where language servers are started.
    pub remote: Option<RemoteSession>,
    /// Every directory that may hold installed extensions.
    pub extension_roots: Vec<PathBuf>,
    /// Where extension permission decisions are remembered between sessions.
    ///
    /// `None` keeps decisions only for this session. Scenarios use this, and deco
    /// uses it when it cannot determine its configuration directory.
    pub permissions_file: Option<PathBuf>,
    /// User configuration file locations (`settings.json`, `keybindings.json`),
    /// used by `workbench.action.openSettings` and `openGlobalKeybindings`.
    pub config_paths: Option<deco_config::paths::ConfigPaths>,
    /// What a leading `~` in a typed path expands to.
    pub home: Option<PathBuf>,
    /// The base for a relative typed path when the session has no file that
    /// defines a workspace, for example a save-as after starting `deco` with no
    /// arguments.
    pub cwd: Option<PathBuf>,
    /// The terminal size, in cells.
    pub size: (u16, u16),
}

impl Default for Options {
    fn default() -> Self {
        let env = deco_config::paths::Env::from_process();
        let config_paths =
            deco_config::paths::ConfigPaths::deco(&env, deco_config::paths::Layout::host());
        Self {
            started_with: None,
            workspace: None,
            remote: None,
            extension_roots: extension_roots(),
            permissions_file: config_paths.as_ref().map(|paths| paths.permissions.clone()),
            config_paths,
            home: env.home,
            cwd: std::env::current_dir().ok(),
            size: (80, 24),
        }
    }
}

/// The event loop, with the terminal taken out of it.
///
/// [`run_with`] adds an event source and a painter to this type. It reads keys
/// from crossterm and writes frames to stdout. Everything else is here: what a
/// chord does, which of its outcomes need a filesystem, and when an idle editor
/// saves. This split lets a test drive the loop without a terminal, against a
/// real workspace on disk.
pub struct Driver {
    lsp: Lsp,
    hosts: crate::extensions::Hosts,
    remote: Option<deco_remote::Client>,
    started_with: Option<PathBuf>,
    extension_roots: Vec<PathBuf>,
    config_paths: Option<deco_config::paths::ConfigPaths>,
    home: Option<PathBuf>,
    cwd: Option<PathBuf>,
    width: u16,
    height: u16,
    dirty: bool,
    /// When the document last changed, for `files.autoSave: "afterDelay"`. `None`
    /// while there is nothing to save.
    edited_at: Option<u64>,
    /// Where the file tree is rooted, if there is a workspace.
    ///
    /// Stored rather than recomputed per keystroke, so the tree always reads
    /// from the root it was built against.
    tree_root: Option<PathBuf>,
    /// The workspace's `git` status, collected outside the loop.
    scm: crate::scm::Scm,
    /// The open files' state on disk, for noticing changes made by other
    /// programs. Unused in a remote session.
    disk: crate::disk::DiskWatch,
    /// Copies waiting to be sent to the terminal's clipboard.
    clipboard: crate::clipboard::Pending,
    /// The shells running in the panel's terminals.
    terminals: Vec<Shell>,
    /// Files for which the most recent task published diagnostics, cleared before
    /// the next task with problem matchers starts.
    last_task_files: Vec<PathBuf>,
    /// Tasks currently loaded for the active task picker, indexed by entry ID.
    offered_tasks: Vec<crate::tasks::TaskConfig>,
    /// Which machine a terminal's shell runs on.
    terminal_at: TerminalAt,
    /// When the file tree's shown directories were last read again.
    tree_refreshed_ms: Option<u64>,
    /// Where the next tree refresh starts in the list of shown directories,
    /// so a tree with more than [`TREE_REFRESH_LIMIT`] of them is covered over
    /// successive passes rather than always from the top.
    tree_refresh_from: usize,
    /// What the primary button is holding between a press and its release.
    held: Held,
    /// The last press of the primary button: its cell, when, and how many
    /// quick presses it ended, for double and triple clicks.
    last_press: Option<((u16, u16), u64, u8)>,
}

/// What a press of the primary button started, which a drag continues.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Nothing a drag moves.
    Nothing,
    /// A selection in the text, of the group whose top-left cell is this.
    Text { top: u16, left: u16 },
    /// A selection in the shown terminal, whose screen starts at this cell.
    Terminal { top: u16, left: u16 },
    /// Mouse events the program in the shown terminal asked for, whose screen
    /// starts at this cell.
    Program { top: u16, left: u16 },
}

/// How close in time two presses on one cell must be to count as one double
/// or triple click.
const MULTI_CLICK_MS: u64 = 400;

/// Rows the wheel scrolls per step, as VS Code scrolls the text.
const WHEEL_ROWS: isize = 3;

impl Driver {
    /// Starts a language server, scans the extension directories and sizes the
    /// session. These are the one-time steps before the first keystroke.
    pub fn start(session: &mut Session, options: Options) -> Self {
        let Options {
            started_with,
            workspace,
            remote,
            extension_roots,
            permissions_file,
            config_paths,
            home,
            cwd,
            size: (width, height),
        } = options;

        resize(session, width, height);

        let clipboard = crate::clipboard::Pending::default();
        session.clipboard = Box::new(crate::clipboard::TerminalClipboard::new(clipboard.clone()));

        let mut disk = crate::disk::DiskWatch::default();
        if remote.is_none() {
            for path in session.open_paths() {
                disk.remember(&path);
            }
        }

        let mut remote_terminal = None;
        let (location, remote, remote_scm, is_remote) = match remote {
            Some(RemoteSession {
                client,
                scm,
                location,
                terminal,
            }) => {
                remote_terminal = terminal;
                (location, Some(client), scm, true)
            }
            None => (crate::lsp::Location::Here, None, None, false),
        };
        let local_workspace = workspace.or_else(|| workspace_root(started_with.as_deref()));
        let workspace_roots = match &location {
            crate::lsp::Location::Remote { workspace, .. } => Some(workspace.clone()),
            crate::lsp::Location::Here => local_workspace.clone(),
        };
        let mut lsp = Lsp::with_location(session, local_workspace, location);
        // Started the same way in both cases. A remote session runs its servers on
        // the machine that holds the files, because only that machine can read
        // them.
        lsp.attach(session);
        session.frontend_commands = frontend_commands();
        // A remote server sends and receives text, which it reads and writes
        // as UTF-8, so no other encoding can be chosen.
        session.set_utf8_only(is_remote);

        // The file tree root. The language server and quick open use the same
        // root, so `ctrl+p` and the tree show the same workspace. In a remote
        // session it is the workspace given to the server, a path on the remote
        // machine.
        let tree_root = workspace_roots.clone();
        if let Some(root) = tree_root.clone() {
            session.set_workspace_root(root);
        }

        // Installed extensions are listed in the palette whether or not they have
        // started. Invoking one starts it. The scan happens here, like the theme
        // scan, because the core has no filesystem access.
        let catalogue = crate::extensions::discover(&extension_roots);
        session.problems.extend(catalogue.problems.iter().cloned());
        session
            .problems
            .extend(crate::extensions::untrusted_host_overrides(
                &session.settings,
            ));
        session
            .frontend_commands
            .extend(crate::extensions::rows_for(&catalogue, &session.settings));

        Self {
            lsp,
            hosts: {
                let hosts = crate::extensions::Hosts::rooted(
                    catalogue,
                    // The workspace path as the machine holding it names it. In a
                    // remote session this is a directory on the remote machine. An
                    // extension granted `readFile: workspace` gets exactly the
                    // directory the session is editing, and nothing when there is
                    // no workspace.
                    workspace_roots.into_iter().collect(),
                );
                match permissions_file {
                    Some(path) => hosts.remembering(path),
                    None => hosts,
                }
            },
            remote,
            started_with,
            extension_roots,
            config_paths,
            home,
            cwd,
            width,
            height,
            dirty: true,
            edited_at: None,
            scm: match remote_scm {
                Some(client) => crate::scm::Scm::remote(
                    client,
                    tree_root.clone().expect("a remote session has a workspace"),
                ),
                None => crate::scm::Scm::new(
                    &session.settings,
                    // An older remote server does not advertise the SCM methods.
                    // Its path must still never be passed to the local git.
                    tree_root.clone().filter(|_| !is_remote),
                ),
            },
            tree_root,
            disk,
            clipboard,
            terminals: Vec::new(),
            last_task_files: Vec::new(),
            offered_tasks: Vec::new(),
            terminal_at: if is_remote {
                TerminalAt::Remote(remote_terminal)
            } else {
                TerminalAt::Here
            },
            tree_refreshed_ms: None,
            tree_refresh_from: 0,
            held: Held::Nothing,
            last_press: None,
        }
    }

    /// Whether anything has changed since the last frame was taken.
    pub fn needs_redraw(&self) -> bool {
        self.dirty
    }

    /// Returns the frame to paint and marks the driver as drawn.
    pub fn frame(&mut self, session: &mut Session) -> Frame {
        // The find bar uses a row, so the text area's height depends on whether
        // it is open, which the last keypress may have changed.
        resize(session, self.width, self.height);
        // The panel may have changed size with it.
        fit_terminal(&mut self.terminals, session);
        // The marks are derived from the buffer, so they are updated here rather
        // than in the renderer. `render` holds the session by shared reference,
        // and the alternative would be a diff per frame. When nothing has been
        // typed, this is one version comparison per document.
        session.refresh_diffs();
        self.dirty = false;
        // Pass both overlays, not just the hover, so the completion list is
        // drawn. When both are present, the list is shown because it is the one
        // being interacted with.
        render::render_with_overlays(
            session,
            self.width as usize,
            self.height as usize,
            self.lsp.hover(),
            self.lsp.suggest(),
        )
    }

    /// The current frame dimensions in cells `(width, height)`.
    pub fn cell_size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    /// The terminal changed size.
    pub fn resize(&mut self, session: &mut Session, width: u16, height: u16) {
        self.width = width;
        self.height = height;
        resize(session, width, height);
        self.dirty = true;
    }

    /// Collects pending messages from the language server and the extension hosts.
    pub fn poll(&mut self, session: &mut Session, now_ms: u64) {
        // Destructured so the language server and the hosts can both be
        // advanced while the connection is borrowed. Their file requests use the
        // same connection the editor reads and writes with, because in a remote
        // session the files are on the remote machine.
        let Self {
            lsp,
            hosts,
            remote,
            dirty,
            ..
        } = self;
        let mut files = match remote.as_mut() {
            Some(client) => crate::extensions::Files::Remote(client),
            None => crate::extensions::Files::Here,
        };
        *dirty |= lsp.poll(session, &mut files);
        hosts.poll(session, &mut files, now_ms);
        // Polled after the others, so a `git status` result that arrives in this
        // iteration appears on the same frame as the change that caused it.
        *dirty |= self.scm.poll(session);
        if session.take_checkout_completed() {
            reload_after_checkout(session, lsp, remote.as_mut(), self.tree_root.as_deref());
            // Git changed these files on deco's behalf, and the clean ones now
            // show what is on disk. Without this, a save before the next check
            // would take the checkout for another program's change. A file
            // with unsaved changes keeps its old record, so a change made to
            // it by someone else is still noticed.
            if remote.is_none() {
                for path in session.open_paths() {
                    if session.is_dirty_at(&path) == Some(false) {
                        self.disk.remember(&path);
                    }
                }
            }
            *dirty = true;
        }
        *dirty |= pump_terminal(&mut self.terminals, &mut self.last_task_files, session);
    }

    /// How long the event loop waits for a key before polling again.
    ///
    /// Shorter while a shell is running, so its output appears as it is
    /// written rather than up to one interval later.
    pub fn poll_interval(&self) -> Duration {
        if !self.terminals.is_empty() {
            TERMINAL_POLL_INTERVAL
        } else {
            LSP_POLL_INTERVAL
        }
    }

    /// Handles an interval with no keystroke: the same poll, plus the auto-save
    /// check.
    ///
    /// Checked on the idle path only. Saving while keys are still arriving would
    /// write once per keystroke, which the delay exists to prevent.
    pub fn idle(&mut self, session: &mut Session, now_ms: u64) -> Result<()> {
        self.poll(session, now_ms);
        if self.remote.is_none() {
            self.check_disk(session, now_ms);
            self.refresh_tree(session, now_ms);
        }
        let Some(at) = self.edited_at else {
            return Ok(());
        };
        let idle = now_ms.saturating_sub(at);
        if auto_save_due(&session.document.settings, idle, session.document.dirty) {
            if save(
                session,
                self.remote.as_mut(),
                &mut self.disk,
                self.config_paths.as_ref(),
                &self.extension_roots,
                false,
            )? {
                self.lsp.saved(session);
            }
            self.edited_at = None;
            self.dirty = true;
        } else if !session.document.dirty {
            // Saved by hand in the meantime.
            self.edited_at = None;
        }
        Ok(())
    }

    /// What to write to the terminal besides the frame: the OSC 52 sequence
    /// that puts the latest copy on the clipboard.
    ///
    /// `deco.clipboard.osc52: false` keeps copies inside deco, for a terminal
    /// that shows the sequence instead of acting on it.
    pub fn terminal_output(&mut self, session: &Session) -> Option<String> {
        let text = self.clipboard.take()?;
        session
            .settings
            .get_bool("deco.clipboard.osc52", None)
            .unwrap_or(true)
            .then(|| crate::clipboard::osc52(&text))
    }

    /// Reads the tree's shown directories again, at most once per
    /// [`TREE_REFRESH_INTERVAL_MS`], so files other programs create, rename
    /// or delete appear without a file watcher.
    ///
    /// Local only: a remote workspace is listed whole, which is too costly to
    /// repeat on a timer. At most [`TREE_REFRESH_LIMIT`] directories are read
    /// per pass, so a tree with many folders open costs a bounded amount;
    /// the next pass continues where this one stopped.
    fn refresh_tree(&mut self, session: &mut Session, now_ms: u64) {
        let Some(root) = self.tree_root.clone() else {
            return;
        };
        if self
            .tree_refreshed_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < TREE_REFRESH_INTERVAL_MS)
        {
            return;
        }
        self.tree_refreshed_ms = Some(now_ms);
        let shown = session.directories_to_refresh();
        let (batch, next) = refresh_batch(shown.len(), self.tree_refresh_from);
        self.tree_refresh_from = next;
        let mut changed = false;
        for dir in batch.map(|index| shown[index].clone()) {
            let entries = crate::files::list_dir(&root, &dir, &session.settings);
            changed |= session.refresh_directory(&dir, entries);
        }
        if changed {
            // A directory that reappeared may need reading if it is expanded.
            let _ = fill_tree(session, &root, None);
            self.dirty = true;
        }
    }

    /// Applies changes other programs made to the open files.
    fn check_disk(&mut self, session: &mut Session, now_ms: u64) {
        let changes = self.disk.check(session, now_ms);
        if changes.is_empty() {
            return;
        }
        for change in &changes {
            session.status = Some(match change {
                crate::disk::Change::Reloaded(path) => {
                    format!("Reloaded {}: it changed on disk", path.display())
                }
                crate::disk::Change::Conflict(path) => format!(
                    "{} changed on disk; your unsaved changes are kept. Saving asks before \
                     overwriting it, and Revert File loads it",
                    path.display()
                ),
                crate::disk::Change::Gone(path) => format!(
                    "{} can no longer be read from disk; the tab keeps its text",
                    path.display()
                ),
            });
        }
        self.lsp.changed(session);
        self.dirty = true;
    }

    /// Stops the language server and the source-control worker after the loop ends.
    pub fn shutdown(&mut self) {
        self.terminals.clear();
        self.lsp.detach();
        self.scm.shutdown();
    }

    /// Processes one keystroke. The core handles the chord, then this method
    /// handles any outcome that needs resources the core does not have.
    pub fn key(&mut self, session: &mut Session, chord: Chord, now_ms: u64) -> Result<Flow> {
        // Recorded before the chord runs. A printable key both inserts itself
        // and narrows an open list, and the key cannot be recovered afterwards.
        let typed = printable(&chord);
        let was_backspace = chord.key
            == deco_keymap::keys::Key::Named(deco_keymap::keys::NamedKey::Backspace)
            && !chord.modifiers.ctrl
            && !chord.modifiers.alt
            && !chord.modifiers.meta;
        self.act(session, now_ms, typed, was_backspace, |session| {
            session.handle_chord(chord, now_ms)
        })
    }

    /// Handles a mouse event at a cell of the frame: what is under it decides
    /// what the press, drag, release or wheel does. See [`crate::mouse`].
    pub fn mouse(&mut self, session: &mut Session, event: Mouse, now_ms: u64) -> Result<Flow> {
        let (width, height) = (usize::from(self.width), usize::from(self.height));
        let under = crate::mouse::hit(
            session,
            width,
            height,
            usize::from(event.col),
            usize::from(event.row),
        );
        self.dirty = true;
        match event.action {
            Action::Press(Button::Left) => {
                let count = self.count_press(event, now_ms);
                let click = Click {
                    count,
                    extend: event.shift,
                    alt: event.alt,
                };
                self.held = Held::Nothing;
                match under {
                    Hit::Text { group, row, col } => {
                        self.held = Held::Text {
                            top: event.row - row as u16,
                            left: event.col - col as u16,
                        };
                        self.act(session, now_ms, None, false, |s| {
                            s.click_text(group, row, col, click)
                        })
                    }
                    Hit::Tab { index } => {
                        self.act(session, now_ms, None, false, |s| s.click_tab(index))
                    }
                    Hit::SideBar { line } => self.act(session, now_ms, None, false, |s| {
                        s.click_side_bar(line, click)
                    }),
                    Hit::SideBarHeading => self.act(session, now_ms, None, false, |s| {
                        s.run("workbench.action.focusSideBar", None, now_ms)
                    }),
                    Hit::Problem { index } => {
                        self.act(session, now_ms, None, false, |s| s.click_problem(index))
                    }
                    Hit::Terminal { row, col } => {
                        let (top, left) = (event.row - row as u16, event.col - col as u16);
                        if program_wants_mouse(session, event) {
                            self.held = Held::Program { top, left };
                            return self.report_to_program(session, event, row, col, now_ms);
                        }
                        self.held = Held::Terminal { top, left };
                        self.act(session, now_ms, None, false, |s| s.press_terminal(row, col))
                    }
                    Hit::TerminalTab { index } => {
                        self.act(session, now_ms, None, false, |s| s.select_terminal(index))
                    }
                    Hit::Panel => self.act(session, now_ms, None, false, Session::click_panel),
                    Hit::Prompt { row } => self.act(session, now_ms, None, false, |s| {
                        s.click_prompt(row, now_ms)
                    }),
                    Hit::Other => Ok(Flow::Continue),
                }
            }
            Action::Drag(Button::Left) => match self.held {
                Held::Text { top, left } => {
                    let row = event.row as isize - top as isize;
                    let col = usize::from(event.col.saturating_sub(left));
                    self.act(session, now_ms, None, false, |s| s.drag_text(row, col))
                }
                Held::Terminal { top, left } => {
                    let (row, col) = (
                        event.row.saturating_sub(top),
                        event.col.saturating_sub(left),
                    );
                    self.act(session, now_ms, None, false, |s| {
                        s.drag_terminal(usize::from(row), usize::from(col))
                    })
                }
                Held::Program { top, left } => {
                    let (row, col) = (
                        event.row.saturating_sub(top),
                        event.col.saturating_sub(left),
                    );
                    self.report_to_program(
                        session,
                        event,
                        usize::from(row),
                        usize::from(col),
                        now_ms,
                    )
                }
                Held::Nothing => Ok(Flow::Continue),
            },
            Action::Release(_) => {
                session.release_mouse();
                let held = std::mem::replace(&mut self.held, Held::Nothing);
                if let Held::Program { top, left } = held {
                    let (row, col) = (
                        event.row.saturating_sub(top),
                        event.col.saturating_sub(left),
                    );
                    return self.report_to_program(
                        session,
                        event,
                        usize::from(row),
                        usize::from(col),
                        now_ms,
                    );
                }
                Ok(Flow::Continue)
            }
            Action::ScrollUp | Action::ScrollDown => {
                let rows = if event.action == Action::ScrollUp {
                    -WHEEL_ROWS
                } else {
                    WHEEL_ROWS
                };
                match under {
                    Hit::Prompt { .. } => {
                        let step = if event.action == Action::ScrollUp {
                            -1
                        } else {
                            1
                        };
                        session.scroll_prompt(step);
                    }
                    Hit::Text { group, .. } => {
                        session.scroll_text(group, rows);
                    }
                    Hit::SideBar { .. } | Hit::SideBarHeading
                        if crate::mouse::side_bar_scrollable(session) =>
                    {
                        session.scroll_side_bar(rows);
                    }
                    Hit::Problem { .. } => {
                        session.scroll_problems(rows);
                    }
                    Hit::Panel if session.panel_view() == deco_editor::PanelView::Problems => {
                        session.scroll_problems(rows);
                    }
                    Hit::Panel if session.panel_view() == deco_editor::PanelView::Output => {
                        session.scroll_output(rows);
                    }
                    Hit::Terminal { row, col } if program_wants_mouse(session, event) => {
                        return self.report_to_program(session, event, row, col, now_ms);
                    }
                    Hit::Terminal { .. } => {
                        session.scroll_terminal(rows);
                    }
                    _ => {}
                }
                Ok(Flow::Continue)
            }
            Action::Press(Button::Middle) => match under {
                Hit::Tab { index } => {
                    self.act(session, now_ms, None, false, |s| s.close_tab_at(index))
                }
                Hit::TerminalTab { index } => {
                    self.act(session, now_ms, None, false, |s| s.close_terminal_at(index))
                }
                Hit::Terminal { row, col } if program_wants_mouse(session, event) => {
                    self.held = Held::Program {
                        top: event.row - row as u16,
                        left: event.col - col as u16,
                    };
                    self.report_to_program(session, event, row, col, now_ms)
                }
                _ => {
                    self.dirty = false;
                    Ok(Flow::Continue)
                }
            },
            // Other buttons and bare moves matter only to a program that
            // asked for them.
            Action::Press(_) | Action::Drag(_) | Action::Move => match under {
                Hit::Terminal { row, col } if program_wants_mouse(session, event) => {
                    // Held, so the release reaches the program too.
                    if matches!(event.action, Action::Press(_)) {
                        self.held = Held::Program {
                            top: event.row - row as u16,
                            left: event.col - col as u16,
                        };
                    }
                    self.report_to_program(session, event, row, col, now_ms)
                }
                _ => {
                    self.dirty = false;
                    Ok(Flow::Continue)
                }
            },
        }
    }

    /// How many quick presses on one cell this press ends: 1, 2 or 3.
    fn count_press(&mut self, event: Mouse, now_ms: u64) -> u8 {
        let cell = (event.col, event.row);
        let count = match self.last_press {
            Some((at, when, count))
                if at == cell && now_ms.saturating_sub(when) <= MULTI_CLICK_MS =>
            {
                count % 3 + 1
            }
            _ => 1,
        };
        self.last_press = Some((cell, now_ms, count));
        count
    }

    /// Sends `event` to the program in the shown terminal, at `row` and `col`
    /// of its screen, in the encoding it asked for.
    fn report_to_program(
        &mut self,
        session: &mut Session,
        event: Mouse,
        row: usize,
        col: usize,
        now_ms: u64,
    ) -> Result<Flow> {
        use deco_term::input::{MouseAction, MouseButton};
        let button = |button: Button| match button {
            Button::Left => MouseButton::Left,
            Button::Middle => MouseButton::Middle,
            Button::Right => MouseButton::Right,
        };
        let action = match event.action {
            Action::Press(b) => MouseAction::Press(button(b)),
            Action::Release(b) => MouseAction::Release(button(b)),
            Action::Drag(b) => MouseAction::Drag(button(b)),
            Action::Move => MouseAction::Move,
            Action::ScrollUp => MouseAction::WheelUp,
            Action::ScrollDown => MouseAction::WheelDown,
        };
        let Some(modes) = session.terminal().map(|terminal| terminal.screen().modes()) else {
            return Ok(Flow::Continue);
        };
        let report = deco_term::input::MouseReport {
            action,
            col,
            row,
            shift: event.shift,
            alt: event.alt,
            ctrl: event.ctrl,
        };
        match deco_term::input::encode_mouse(&report, modes) {
            Some(bytes) => self.act(session, now_ms, None, false, |s| s.send_to_terminal(&bytes)),
            None => Ok(Flow::Continue),
        }
    }

    /// Runs `run` on the session, then does what its outcome needs that the
    /// core cannot: files, language servers, Git, terminals. Shared by keys
    /// and the mouse, so a click that opens a file does what `enter` does.
    fn act(
        &mut self,
        session: &mut Session,
        now_ms: u64,
        typed: Option<char>,
        was_backspace: bool,
        run: impl FnOnce(&mut Session) -> Outcome,
    ) -> Result<Flow> {
        let Self {
            lsp,
            hosts,
            remote,
            started_with: path,
            extension_roots,
            config_paths,
            home,
            cwd,
            dirty,
            edited_at,
            tree_root,
            scm,
            disk,
            terminals,
            last_task_files,
            offered_tasks,
            terminal_at,
            tree_refreshed_ms,
            tree_refresh_from,
            ..
        } = self;
        *dirty = true;
        // Recorded to detect a tab switch. The chord may show a different
        // document, and the language server must be told which file is active.
        let path_before = session.document.path.clone();
        let was_dirty = session.document.dirty;
        // The language is recorded too. `ctrl+k m` can change it without
        // changing the document, and a different language uses a different
        // server.
        let language_before = session.document.language().map(str::to_owned);

        let outcome = run(session);
        // A key typed into the terminal is not an edit of the document, so
        // none of the handling below applies to it.
        if outcome == Outcome::TerminalInput {
            pump_terminal(terminals, last_task_files, session);
            return Ok(Flow::Continue);
        }
        match outcome {
            Outcome::StartTerminal { id, cols, rows } => {
                let root = tree_root.clone().or_else(|| cwd.clone());
                start_terminal(
                    session,
                    terminals,
                    terminal_at,
                    root.as_deref(),
                    (id, cols, rows),
                );
            }
            Outcome::KillTerminal(id) => terminals.retain(|shell| shell.id != id),
            Outcome::Quit => return Ok(Flow::Quit),
            Outcome::Save => {
                let saved = save(
                    session,
                    remote.as_mut(),
                    disk,
                    config_paths.as_ref(),
                    extension_roots,
                    true,
                )?;
                if saved {
                    lsp.saved(session);
                }
            }
            // The picker selected a theme. The frontend reads it.
            Outcome::LoadTheme { label, path } => match load_theme(&label, path.as_deref()) {
                Ok(theme) => {
                    if let Outcome::Message(report) = session.set_theme(theme) {
                        session.status = Some(report);
                    }
                }
                Err(error) => {
                    session.status = Some(error.clone());
                    session.problems.push(error);
                }
            },
            // The prompt returned a path. The frontend resolves it and writes
            // the file.
            Outcome::SaveAs(target) => {
                // In a remote session the typed name refers to the remote side,
                // so it is used exactly as typed. `resolve_path` applies to the
                // local machine (`~` expansion and this process's working
                // directory), and a locally resolved name would be unknown to
                // the server. The session's other paths are remote paths relative
                // to the served workspace. The server rejects every path outside
                // that workspace, including a locally resolved absolute path, so
                // mixing the two namespaces would make every later save fail.
                //
                // Save-as therefore cannot copy a remote file to the local
                // machine. As described in `run_with`, a session has a single
                // workspace.
                let target = match remote {
                    Some(_) => target,
                    None => resolve_path_in_workspace(
                        &target,
                        tree_root.as_deref(),
                        path.as_deref(),
                        home.as_deref(),
                        cwd.as_deref(),
                    ),
                };
                session.prepare_save(now_ms);
                let contents = session.save_contents();
                let written = match remote.as_mut() {
                    Some(client) => client
                        .write(&target.display().to_string(), &contents)
                        .map_err(|error| format!("{}: {error}", target.display())),
                    None => write_file(&target, &contents, session.document.encoding),
                };
                match written {
                    Ok(()) => {
                        if remote.is_none() {
                            disk.remember(&target);
                        }
                        if let Outcome::Message(report) = session.rename_to(target) {
                            session.status = Some(report);
                        }
                        // A different path is a different document to the
                        // server, and possibly a different language.
                        lsp.attach(session);
                        lsp.saved(session);
                    }
                    Err(error) => {
                        session.status = Some(error.clone());
                        session.problems.push(error);
                    }
                }
            }
            // The core requested the file's contents on disk. The frontend
            // reads it.
            Outcome::Revert => {
                let target = session.document.path.clone();
                // Read the file from the machine that holds it. In a remote
                // session the path is relative to the remote workspace. Reading
                // it locally would resolve it against this process's working
                // directory, which either fails or finds an unrelated local file.
                // Revert discards unsaved work, so reading the wrong file must
                // be avoided.
                let read = target.as_deref().map(|target| match remote.as_mut() {
                    Some(client) => client
                        .read(&target.display().to_string())
                        .map_err(|error| std::io::Error::other(error.to_string())),
                    // In the encoding the document has, unless the file now
                    // starts with a byte order mark that says otherwise.
                    None => crate::text_file::read(
                        target,
                        session.encoding_of(target).unwrap_or_default(),
                    )
                    .map(|(text, encoding)| {
                        session.set_encoding_of(target, encoding);
                        text
                    }),
                });
                match read {
                    Some(Ok(text)) => {
                        if let (None, Some(target)) = (remote.as_ref(), target.as_deref()) {
                            disk.remember(target);
                        }
                        if let Outcome::Message(report) = session.revert_to(&text) {
                            session.status = Some(report);
                        }
                        lsp.changed(session);
                    }
                    Some(Err(error)) => {
                        // Keep the unsaved edits. A read failure must not
                        // discard them.
                        let path = target.unwrap_or_default();
                        session.status =
                            Some(format!("could not read {}: {error}", path.display()));
                    }
                    None => {}
                }
            }
            // A remote server sends and receives text, which it reads and
            // writes as UTF-8, so an encoding cannot be chosen there.
            Outcome::ReopenWithEncoding(_) | Outcome::SaveWithEncoding(_) if remote.is_some() => {
                session.status = Some(
                    "a remote session reads and writes files as UTF-8; the encoding cannot be changed"
                        .to_owned(),
                );
            }
            Outcome::ReopenWithEncoding(encoding) => {
                // The session sends this only for a clean document with a path.
                if let Some(target) = session.document.path.clone() {
                    match crate::text_file::read_as(&target, encoding) {
                        Ok((text, read_in)) => {
                            disk.remember(&target);
                            session.set_encoding_of(&target, read_in);
                            session.revert_to(&text);
                            session.status = Some(format!(
                                "Reopened {} as {}",
                                target.display(),
                                read_in.label()
                            ));
                            lsp.changed(session);
                        }
                        Err(error) => {
                            session.status =
                                Some(format!("could not reopen {}: {error}", target.display()));
                        }
                    }
                }
            }
            Outcome::SaveWithEncoding(encoding) => {
                // The new encoding is the document's only once the file is in
                // it; a refused or failed write keeps the old one.
                let before = session.document.encoding;
                session.document.encoding = encoding;
                if save(
                    session,
                    None,
                    disk,
                    config_paths.as_ref(),
                    extension_roots,
                    true,
                )? {
                    lsp.saved(session);
                } else {
                    session.document.encoding = before;
                }
            }
            Outcome::OpenConfigFile(kind) => {
                if remote.is_some() {
                    session.status = Some(
                        "local user configuration cannot be edited in a remote session".to_owned(),
                    );
                } else if let Some(paths) = config_paths.as_ref() {
                    let (target, seed) = match kind {
                        deco_editor::commands::ConfigFileKind::Settings => {
                            (paths.settings.clone(), "{\n    \n}\n")
                        }
                        deco_editor::commands::ConfigFileKind::Keybindings => {
                            (paths.keybindings.clone(), "[\n    \n]\n")
                        }
                    };
                    if session.encoding_of(&target).is_some() {
                        session.open(target, "");
                    } else {
                        let default_enc =
                            crate::text_file::default_encoding(&session.settings, &target);
                        match crate::text_file::read(&target, default_enc) {
                            Ok((text, read_encoding)) => {
                                disk.remember(&target);
                                session.open(target.clone(), &text);
                                session.set_encoding_of(&target, read_encoding);
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                session.open(target.clone(), seed);
                                session.set_encoding_of(&target, default_enc);
                                let at = session
                                    .document
                                    .buffer
                                    .clamp_position(deco_core::Position::new(1, 4));
                                session.view.selections = deco_core::SelectionSet::caret(at);
                                session.view.reveal_cursor(
                                    &session.document.buffer,
                                    &session.document.settings,
                                );
                            }
                            Err(error) => {
                                session.status =
                                    Some(format!("could not open {}: {error}", target.display()));
                            }
                        }
                    }
                } else {
                    session.status =
                        Some("could not determine the configuration directory".to_owned());
                }
            }
            Outcome::OpenFolder(target) => {
                if remote.is_some() {
                    session.status =
                        Some("cannot switch workspace folder in a remote session".to_owned());
                } else {
                    let base = tree_root
                        .clone()
                        .or_else(|| workspace_root(path.as_deref()))
                        .or_else(|| cwd.clone());
                    let resolved = resolve_folder_path(&target, home.as_deref(), base.as_deref());
                    if !resolved.exists() {
                        session.status =
                            Some(format!("folder {} does not exist", resolved.display()));
                    } else if !resolved.is_dir() {
                        session.status = Some(format!("{} is not a directory", resolved.display()));
                    } else {
                        switch_workspace_folder(
                            session,
                            resolved,
                            tree_root,
                            tree_refreshed_ms,
                            tree_refresh_from,
                            config_paths.as_ref(),
                            lsp,
                            scm,
                            hosts,
                            last_task_files,
                            offered_tasks,
                        );
                    }
                }
            }
            Outcome::RunTask(chosen) => {
                if let Some(task) = chosen
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| offered_tasks.get(index))
                    .cloned()
                {
                    let base = tree_root
                        .clone()
                        .or_else(|| workspace_root(path.as_deref()))
                        .or_else(|| cwd.clone())
                        .unwrap_or_else(|| PathBuf::from("."));
                    let root = crate::tasks::tasks_workspace_root(&base);
                    spawn_workspace_task(
                        session,
                        &task,
                        &root,
                        terminals,
                        terminal_at,
                        last_task_files,
                    );
                }
            }
            // The user chose a remembered permission to forget. The decision is
            // withdrawn, and the extension asks again the next time it needs
            // that permission.
            Outcome::ForgetExtensionPermission(chosen) => {
                hosts.forget_permission(session, &chosen);
            }
            // The user answered an extension's permission request. The request
            // has been waiting in `hosts`; this sends the reply.
            Outcome::ExtensionConsent { allow } => {
                let mut files = match remote.as_mut() {
                    Some(client) => crate::extensions::Files::Remote(client),
                    None => crate::extensions::Files::Here,
                };
                hosts.answer_consent(session, allow, &mut files, now_ms);
            }
            // The new name has been entered. The language server computes the
            // changes and applying them needs a filesystem, so both steps are
            // handled here rather than in the core.
            Outcome::Rename { new_name } => lsp.request_rename(session, &new_name),
            // The chosen action. The list it indexes belongs to the frontend.
            Outcome::CodeAction(id) => {
                // Use the connection when there is one, because the action's edit
                // names files on the machine where the server runs.
                let mut files = match remote.as_mut() {
                    Some(client) => crate::extensions::Files::Remote(client),
                    None => crate::extensions::Files::Here,
                };
                lsp.run_code_action(session, &id, &mut files);
            }
            // The prompt returned a search query. The frontend searches the
            // workspace. In a remote session the search runs on the remote
            // machine, because the files are there. A local search would
            // report matches in files the editor is not showing.
            Outcome::SearchInFiles { query, options } if remote.is_some() => {
                let client = remote.as_mut().expect("a remote session");
                match client.search(&query, options) {
                    Ok(found) => {
                        let matches = remote_matches(&found, &session.settings);
                        let (truncated, count) = (found.truncated, matches.len());
                        session.offer_search_results(&query, matches);
                        if truncated {
                            session.status = Some(format!(
                                "{count} matches for `{query}`, and there may be more"
                            ));
                        }
                    }
                    // A failed search leaves the session unchanged. Nothing was
                    // opened or modified, so there is nothing to undo.
                    Err(error) => {
                        session.status = Some(format!("could not search the remote: {error}"))
                    }
                }
            }
            Outcome::SearchInFiles { query, options } => {
                let root = tree_root
                    .clone()
                    .or_else(|| workspace_root(path.as_deref()))
                    .unwrap_or_else(|| PathBuf::from("."));
                let found = crate::files::search(&root, &session.settings, &query, options);
                let (truncated, count) = (found.truncated, found.matches.len());
                session.offer_search_results(&query, found.matches);
                if truncated {
                    session.status = Some(format!(
                        "{count} matches for `{query}`, and there may be more"
                    ));
                }
            }
            // The search finds *which files* match. The session builds the edit
            // as one undoable action. Both steps run here because only the
            // frontend knows where the files are.
            Outcome::ReplaceInFiles {
                query,
                replacement,
                options,
            } => {
                let root = tree_root
                    .clone()
                    .or_else(|| workspace_root(path.as_deref()))
                    .unwrap_or_else(|| PathBuf::from("."));
                let searched = match remote.as_mut() {
                    Some(client) => client
                        .search(&query, options)
                        .map(|found| {
                            let paths = matched_paths(
                                found
                                    .matches
                                    .iter()
                                    .filter(|entry| {
                                        !crate::files::excluded_by_settings(
                                            &session.settings,
                                            &entry.path,
                                        )
                                    })
                                    .map(|entry| PathBuf::from(&entry.path)),
                            );
                            (paths, found.truncated)
                        })
                        .map_err(|error| format!("could not search the remote: {error}")),
                    None => {
                        let found = crate::files::search(&root, &session.settings, &query, options);
                        let paths = matched_paths(
                            found.matches.iter().map(|entry| PathBuf::from(&entry.id)),
                        );
                        Ok((paths, found.truncated))
                    }
                };

                match searched {
                    // A failed search leaves the session unchanged. Nothing was
                    // opened or modified, so there is nothing to undo.
                    Err(message) => session.status = Some(message),
                    Ok((paths, _)) if paths.is_empty() => {
                        session.status = Some(format!("no matches for `{query}`"));
                    }
                    Ok((paths, truncated)) => {
                        let mut files = match remote.as_mut() {
                            Some(client) => crate::extensions::Files::Remote(client),
                            None => crate::extensions::Files::Here,
                        };
                        let planned = session.plan_replacements(
                            &paths,
                            &query,
                            &replacement,
                            options,
                            |path| files.read(&path.display().to_string()),
                        );
                        match planned.and_then(|plan| session.apply_workspace_edit(plan, now_ms)) {
                            Ok(applied) => {
                                let mut report = applied.summary(&format!("Replaced `{query}`"));
                                // The search stopped early, so there may be
                                // occurrences it did not find. The report says
                                // so explicitly, because the user must know
                                // whether every occurrence was replaced.
                                if truncated {
                                    report.push_str(
                                        " — the search hit its limit, so there may be more",
                                    );
                                }
                                session.status = Some(report);
                            }
                            // Nothing was changed, because the whole plan is
                            // built before anything is applied.
                            Err(error) => session.status = Some(error.to_string()),
                        }
                    }
                }
            }
            Outcome::SaveAll => {
                // The core runs the loop and builds the report. The frontend
                // only performs the write, because only the frontend has
                // filesystem access.
                //
                // A local file changed on disk since deco last read or wrote it
                // is left alone, so other programs' changes are not lost
                // without a question. Saving that file on its own asks.
                let outcome = match remote {
                    Some(_) => session.save_all(write_file),
                    None => session.save_all(|path, contents, encoding| {
                        if disk.changed_since_known(path) {
                            return Err(format!(
                                "{}: changed on disk; save it on its own to overwrite it",
                                path.display()
                            ));
                        }
                        write_file(path, contents, encoding)?;
                        disk.remember(path);
                        Ok(())
                    }),
                };
                if let Outcome::Message(report) = outcome {
                    session.status = Some(report);
                }
                lsp.saved(session);
            }
            // The source-control view chose an operation. Performing it needs
            // the filesystem, which the frontend has.
            Outcome::GitOperation(operation) => {
                scm.apply(session, &operation);
                *dirty = true;
            }
            Outcome::GitBranches => {
                scm.branches(session);
                *dirty = true;
            }
            Outcome::GitCheckoutPreview(target) => {
                scm.checkout_plan(session, target);
                *dirty = true;
            }
            Outcome::GitComparison(request) => {
                scm.compare(session, request);
                *dirty = true;
            }
            Outcome::FileOperation(operation) => {
                let root = session
                    .explorer()
                    .map(|explorer| explorer.root().to_path_buf());
                match perform(&operation, remote.as_mut(), root.as_deref()) {
                    Ok(made) => {
                        // Record the state of a rename's destination or a newly
                        // created path, as the machine that holds it saw it.
                        // Both are undone by acting on that path, and the stamp
                        // lets undo detect whether something else has replaced
                        // it. This runs before `file_operation_done`, which
                        // makes the undo entry available.
                        if let Some(stamp) = made {
                            session.stamp_last_undo(stamp);
                        }
                        session.file_operation_done(&operation);
                        // A delete may have detached open documents. The server
                        // still has them open under URIs that no longer exist.
                        lsp.close_deleted(session);
                        // A new file is opened immediately, as in VS Code. It is
                        // not read back because it is known to be empty.
                        if let deco_editor::FileOperation::CreateFile(path) = &operation {
                            session.open(path.clone(), "");
                        }
                    }
                    Err(error) => {
                        session.file_operation_failed(&operation, &error.to_string());
                        // The local reconciliation checks this machine's disk.
                        // A remote session's paths are the server's, which a
                        // local `exists` would report as missing, releasing
                        // every tab in the workspace for a delete that may
                        // never have happened.
                        match remote {
                            None => reconcile_failure(session, lsp, &operation),
                            Some(_) => reconcile_remote_failure(session, lsp, &operation),
                        }
                    }
                }
            }
            // Quick open or search selected a file. The frontend reads it.
            Outcome::OpenFile { path: target, at } => {
                // Resolved because the path may have been typed: `ctrl+o`
                // accepts `~/notes.txt` and `src/main.rs`. Quick open and
                // search pass absolute paths, which resolve to themselves.
                // In remote mode the path is the server's, relative to the
                // workspace it serves. Resolving it against a local directory
                // would produce a path on the wrong machine.
                let target = match remote {
                    Some(_) => target,
                    None => resolve_path_in_workspace(
                        &target,
                        tree_root.as_deref(),
                        path.as_deref(),
                        home.as_deref(),
                        cwd.as_deref(),
                    ),
                };
                // A file already open keeps the encoding its tab has; a new
                // one takes what it was read in.
                let was_open = session.encoding_of(&target).is_some();
                let mut read_encoding = deco_encoding::Encoding::default();
                let read = match remote.as_mut() {
                    Some(client) => client
                        .read(&target.display().to_string())
                        .map_err(|error| std::io::Error::other(error.to_string())),
                    None => crate::text_file::read(
                        &target,
                        crate::text_file::default_encoding(&session.settings, &target),
                    )
                    .map(|(text, encoding)| {
                        read_encoding = encoding;
                        text
                    }),
                };
                match read {
                    Ok(text) => {
                        if remote.is_none() {
                            disk.remember(&target);
                        }
                        session.open(target.clone(), &text);
                        if remote.is_none() && !was_open {
                            session.set_encoding_of(&target, read_encoding);
                        }
                        if let Some(at) = at {
                            // Clamped, because the file on disk may have
                            // changed since it was searched.
                            let at = session.document.buffer.clamp_position(at);
                            session.view.selections = deco_core::SelectionSet::caret(at);
                            session.view.reveal_cursor(
                                &session.document.buffer,
                                &session.document.settings,
                            );
                        }
                    }
                    Err(error) => {
                        session.status =
                            Some(format!("could not open {}: {error}", target.display()));
                    }
                }
            }
            // Commands the core cannot implement, for example because they
            // need a language server. Each is matched by name, so a mistyped
            // binding is still reported as not implemented.
            Outcome::Frontend(command) => match command.as_str() {
                "editor.action.showHover" => lsp.request_hover(session),
                "editor.action.revealDefinition" => lsp.request_definition(session),
                "editor.action.goToReferences" => lsp.request_references(session),
                "editor.action.rename" => lsp.offer_rename(session),
                "editor.action.quickFix" => lsp.request_code_actions(session),
                "workbench.action.gotoSymbol" => lsp.request_document_symbols(session),
                // The extension directories are scanned here, for the same
                // reason as the file list: the core has no filesystem access.
                "workbench.action.selectTheme" => {
                    let available = crate::themes::list(extension_roots);
                    session.offer_themes(crate::themes::rows(&available));
                }
                "closeHoverWidget" => lsp.dismiss_hover(),
                "editor.action.triggerSuggest" => {
                    lsp.request_completion(session, deco_lsp::requests::CompletionTrigger::Invoked)
                }
                // The workspace is listed here because the core has no
                // filesystem access. The listing comes from the machine that
                // holds the files.
                "workbench.action.quickOpen" if remote.is_some() => {
                    let client = remote.as_mut().expect("just checked");
                    match client.list() {
                        Ok(files) => session.offer_files(
                            files
                                .into_iter()
                                .map(|file| deco_editor::commands::PaletteEntry::new(&file, &file))
                                .collect(),
                        ),
                        Err(error) => {
                            session.status = Some(format!("could not list the remote: {error}"));
                        }
                    }
                }
                "workbench.action.quickOpen" => {
                    let root = tree_root
                        .clone()
                        .or_else(|| workspace_root(path.as_deref()))
                        .unwrap_or_else(|| PathBuf::from("."));
                    let listing = crate::files::list(&root, &session.settings);
                    let truncated = listing.truncated;
                    session.offer_files(listing.files);
                    if truncated {
                        session.status = Some(format!(
                            "showing the first {} files",
                            crate::files::MAX_FILES
                        ));
                    }
                }
                "editor.action.formatDocument" => lsp.request_formatting(session, false),
                "editor.action.formatSelection" => lsp.request_formatting(session, true),
                "workbench.action.tasks.build"
                | "workbench.action.tasks.test"
                | "workbench.action.tasks.runTask" => {
                    if remote.is_some() {
                        session.status =
                            Some("workspace tasks run only in local sessions".to_owned());
                    } else {
                        let root = tree_root
                            .clone()
                            .or_else(|| workspace_root(path.as_deref()))
                            .or_else(|| cwd.clone())
                            .unwrap_or_else(|| PathBuf::from("."));
                        handle_task_command(
                            session,
                            command.as_str(),
                            &root,
                            terminals,
                            terminal_at,
                            last_task_files,
                            offered_tasks,
                        );
                    }
                }
                "hideSuggestWidget" => lsp.dismiss_suggest(),
                "selectNextSuggestion" => {
                    lsp.select_next();
                }
                "selectPrevSuggestion" => {
                    lsp.select_previous();
                }
                "acceptSelectedSuggestion" => {
                    lsp.accept(session, now_ms);
                }
                // Matched before the extension commands, because it is deco's
                // own command rather than one an extension registered.
                "deco.extensions.forgetPermission" => {
                    hosts.offer_permissions(session);
                }
                // An extension command. Its identifier depends on what is
                // installed. Checked last so an extension cannot shadow a
                // core command.
                other if hosts.run_command(session, other) => {}
                other => {
                    session.status = Some(format!("{other} is not implemented yet"));
                }
            },
            _ => {}
        }

        // Local checkout completes in the command arm above. Remote checkout
        // completes from `poll`, which runs the same reconciliation there.
        if session.take_checkout_completed() {
            reload_after_checkout(session, lsp, remote.as_mut(), tree_root.as_deref());
        }

        // While the find bar or a prompt has keyboard focus, keystrokes edit
        // the query, not the document. A completion list left open would be
        // narrowed by text that was not typed into the file, so it is closed
        // along with any hover.
        if session.find.visible() || session.prompt.is_some() {
            lsp.dismiss_suggest();
            lsp.dismiss_hover();
        }
        // A printable key both typed itself and narrowed the list. A
        // backspace both deleted and widened it. Both are handled after the
        // command, so the list and the document match.
        else if let Some(c) = typed {
            if !lsp.typed(session, c) {
                // No list was open, so this may be a trigger character, such
                // as `.` or `::`, that should open one.
                if lsp
                    .completion_triggers()
                    .iter()
                    .any(|trigger| trigger.ends_with(c))
                {
                    lsp.request_completion(
                        session,
                        deco_lsp::requests::CompletionTrigger::Character(c.to_string()),
                    );
                }
            }
        } else if was_backspace {
            lsp.backspaced(session);
        }
        // The chord may have switched tabs, for example with ctrl+tab, ctrl+w
        // or a jump that opened a file. `attach` is idempotent, so for the same
        // document it is only a comparison. For a new document it sends
        // didClose/didOpen or starts the right server, and the stored
        // diagnostics for the document are collected.
        if session.document.path != path_before
            || session.document.language().map(str::to_owned) != language_before
        {
            // A hover or completion list from the old document would describe
            // text that is no longer on screen. After a language change it
            // would come from a server no longer responsible for the file.
            lsp.dismiss_hover();
            lsp.dismiss_suggest();
            lsp.attach(session);
            lsp.refresh_diagnostics(session);
        }
        // After the command, so the server receives the current text.
        lsp.changed(session);
        // Close a hover that describes the previous cursor position.
        *dirty |= lsp.cursor_moved(session);

        // The auto-save timer restarts on every edit, so it does not fire
        // while the user is still typing. It is cleared when the document is
        // clean again, whether this keystroke saved it or undid back to the
        // saved state.
        if session.document.dirty {
            *edited_at = Some(now_ms);
        } else if was_dirty {
            *edited_at = None;
        }

        // Any keystroke may have opened a directory in the tree, for example
        // `ctrl+b` showing it for the first time, `right` on a folder, or a
        // reveal expanding down to a file. Filling the tree here rather than in
        // each arm keeps directory reading in one place, which makes it easier
        // to make asynchronous later.
        if let Some(root) = tree_root.clone() {
            fill_tree(session, &root, remote.as_mut())?;
        }
        Ok(Flow::Continue)
    }

    /// The extension hosts' state, for a test or a status line.
    pub fn hosts(&self) -> &crate::extensions::Hosts {
        &self.hosts
    }

    /// The language-server client, for the same reason.
    pub fn lsp(&self) -> &Lsp {
        &self.lsp
    }
}

/// Re-reads every open file after Git replaced the working tree, by a
/// checkout or a discard.
///
/// A file absent on the target branch is detached rather than closed. Its old
/// text remains visible and marked dirty, so it is not lost. All buffers had to
/// be clean before checkout, so this copy is unambiguous.
fn reload_after_checkout(
    session: &mut Session,
    lsp: &mut Lsp,
    mut remote: Option<&mut deco_remote::Client>,
    tree_root: Option<&Path>,
) {
    let paths = session.open_paths();
    let mut detached = 0usize;
    for path in paths {
        let read = match remote.as_deref_mut() {
            Some(client) => client
                .read(&path.display().to_string())
                .map(|text| (text, None))
                .map_err(|error| error.to_string()),
            None => crate::text_file::read(&path, session.encoding_of(&path).unwrap_or_default())
                .map(|(text, encoding)| (text, Some(encoding)))
                .map_err(|error| error.to_string()),
        };
        match read {
            Ok((text, encoding)) => {
                // The file is now what was read, byte order mark included,
                // so its next save uses the encoding it was read in.
                if session.reload_open(&path, &text) {
                    if let Some(encoding) = encoding {
                        session.set_encoding_of(&path, encoding);
                    }
                }
            }
            Err(_) => detached += session.detach_tabs_under(&path),
        }
    }
    if let Some(root) = tree_root {
        session.invalidate_subtree(root);
    }
    lsp.close_deleted(session);
    lsp.attach(session);
    lsp.changed(session);
    if detached > 0 {
        session.status = Some(format!(
            "{}; kept {detached} missing tab{} as unsaved text",
            session
                .status
                .as_deref()
                .unwrap_or("the working tree changed"),
            if detached == 1 { "" } else { "s" }
        ));
    }
}

fn resolve_folder_path(typed: &Path, home: Option<&Path>, base: Option<&Path>) -> PathBuf {
    let text = typed.to_string_lossy();
    let raw = if let Some(rest) = text.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
            match home {
                Some(home) => home.join(rest.trim_start_matches(['/', '\\'])),
                None => typed.to_path_buf(),
            }
        } else {
            typed.to_path_buf()
        }
    } else if typed.is_absolute() {
        typed.to_path_buf()
    } else if let Some(base) = base {
        base.join(typed)
    } else {
        typed.to_path_buf()
    };

    let mut out = PathBuf::new();
    for component in raw.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn switch_workspace_folder(
    session: &mut Session,
    dir: PathBuf,
    tree_root: &mut Option<PathBuf>,
    tree_refreshed_ms: &mut Option<u64>,
    tree_refresh_from: &mut usize,
    config_paths: Option<&deco_config::paths::ConfigPaths>,
    lsp: &mut Lsp,
    scm: &mut crate::scm::Scm,
    hosts: &mut crate::extensions::Hosts,
    last_task_files: &mut Vec<PathBuf>,
    offered_tasks: &mut Vec<crate::tasks::TaskConfig>,
) {
    *tree_root = Some(dir.clone());
    *tree_refreshed_ms = None;
    *tree_refresh_from = 0;
    last_task_files.clear();
    offered_tasks.clear();

    session.clear_workspace_settings();
    for candidate in deco_config::paths::workspace_settings_candidates(&dir) {
        match std::fs::read_to_string(&candidate) {
            Ok(source) => {
                session.set_workspace_settings(&source);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                let msg = format!("{}: {error}", candidate.display());
                session.append_output("config", &msg);
                session.problems.push(msg);
                break;
            }
        }
    }

    reload_workspace_snippets(session, config_paths, &dir);

    session.clear_file_diagnostics();
    session.set_workspace_root(dir.clone());
    hosts.set_workspace_roots(vec![dir.clone()]);

    lsp.detach();
    *lsp = Lsp::new(session, Some(dir.clone()));
    lsp.attach(session);

    scm.shutdown();
    *scm = crate::scm::Scm::new(&session.settings, Some(dir.clone()));

    session.append_output("workspace", &format!("Opened {}", dir.display()));
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.display().to_string());
    session.status = Some(format!("Opened folder {name}"));
}

fn reload_workspace_snippets(
    session: &mut Session,
    config_paths: Option<&deco_config::paths::ConfigPaths>,
    workspace: &Path,
) {
    use deco_config::snippets::FileKind;

    let mut snippets = Vec::new();
    let mut read_dir_snippets = |dir: &Path, workspace_only: bool| {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut files: Vec<(PathBuf, FileKind)> = entries
            .flatten()
            .filter_map(|entry| {
                let kind = FileKind::of(&entry.file_name().to_string_lossy())?;
                let usable = !workspace_only || kind == FileKind::Global;
                (usable && entry.path().is_file()).then(|| (entry.path(), kind))
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, kind) in files {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let (found, problems) = deco_config::snippets::parse(&kind, &text);
                snippets.extend(found);
                for problem in problems {
                    let msg = format!("{}: {problem}", path.display());
                    session.append_output("config", &msg);
                    session.problems.push(msg);
                }
            }
        }
    };

    if let Some(paths) = config_paths {
        if paths.snippets.is_dir() {
            read_dir_snippets(&paths.snippets, false);
        }
    }
    for dir in [workspace.join(".deco"), workspace.join(".vscode")] {
        read_dir_snippets(&dir, true);
    }
    session.snippets = snippets;
}

fn handle_task_command(
    session: &mut Session,
    command: &str,
    base: &Path,
    terminals: &mut Vec<Shell>,
    terminal_at: &TerminalAt,
    last_task_files: &mut Vec<PathBuf>,
    offered_tasks: &mut Vec<crate::tasks::TaskConfig>,
) {
    let root_buf = crate::tasks::tasks_workspace_root(base);
    let root = root_buf.as_path();
    let loaded = crate::tasks::load_tasks(root);
    for problem in &loaded.problems {
        session.append_output("task", problem);
        if !session.problems.contains(problem) {
            session.problems.push(problem.clone());
        }
    }
    if !loaded.found {
        session.status = Some("no tasks.json found in workspace".to_owned());
        return;
    }
    if loaded.tasks.is_empty() {
        session.status = Some("no tasks configured in tasks.json".to_owned());
        return;
    }

    let wanted_group = match command {
        "workbench.action.tasks.build" => Some(crate::tasks::GroupKind::Build),
        "workbench.action.tasks.test" => Some(crate::tasks::GroupKind::Test),
        _ => None,
    };

    if let Some(group) = wanted_group {
        match crate::tasks::select_for_group(&loaded.tasks, group) {
            crate::tasks::GroupSelection::Immediate(index) => {
                let task = loaded.tasks[index].clone();
                spawn_workspace_task(
                    session,
                    &task,
                    root,
                    terminals,
                    terminal_at,
                    last_task_files,
                );
                return;
            }
            crate::tasks::GroupSelection::Pick(indices) => {
                let entries: Vec<_> = indices
                    .iter()
                    .map(|&idx| loaded.tasks[idx].palette_entry(idx))
                    .collect();
                *offered_tasks = loaded.tasks;
                session.offer_tasks(entries);
                return;
            }
            crate::tasks::GroupSelection::FallbackAll => {
                let entries: Vec<_> = loaded
                    .tasks
                    .iter()
                    .enumerate()
                    .map(|(idx, task)| task.palette_entry(idx))
                    .collect();
                *offered_tasks = loaded.tasks;
                session.offer_tasks(entries);
                session.status = Some(match group {
                    crate::tasks::GroupKind::Build => {
                        "no build task marked; choose a task to run".to_owned()
                    }
                    crate::tasks::GroupKind::Test => {
                        "no test task marked; choose a task to run".to_owned()
                    }
                });
                return;
            }
            crate::tasks::GroupSelection::Empty => {}
        }
    }

    let entries: Vec<_> = loaded
        .tasks
        .iter()
        .enumerate()
        .map(|(idx, task)| task.palette_entry(idx))
        .collect();
    *offered_tasks = loaded.tasks;
    session.offer_tasks(entries);
}

fn spawn_workspace_task(
    session: &mut Session,
    task: &crate::tasks::TaskConfig,
    root: &Path,
    terminals: &mut Vec<Shell>,
    terminal_at: &TerminalAt,
    last_task_files: &mut Vec<PathBuf>,
) {
    if !matches!(terminal_at, TerminalAt::Here) {
        session.status = Some("workspace tasks run only in local sessions".to_owned());
        return;
    }
    let Some((id, cols, rows)) = session.allocate_task_terminal() else {
        session.status = Some("no room for the terminal in this window".to_owned());
        return;
    };

    if !task.matchers.is_empty() {
        for prev in last_task_files.drain(..) {
            if session.document.path.as_deref() == Some(prev.as_path()) {
                session.set_diagnostics(Vec::new());
            } else {
                session.set_file_diagnostics(prev, Vec::new());
            }
        }
    }

    let vars = crate::tasks::VariableContext::from_session(root, session);
    let (pty_cmd, resolved_cwd, display) = task.to_pty_command(&vars);
    session.append_output("task", &format!("Running `{}`: {display}", task.label));

    match deco_term::pty::Pty::spawn(&pty_cmd, deco_term::pty::Size { cols, rows }) {
        Ok(pty) => {
            session.terminal_started(id, cols, rows);
            session.set_terminal_title(id, Some(task.label.clone()));
            let header = format!("> Executing task: {} ({display})\r\n", task.label);
            session.terminal_output(id, header.as_bytes());
            terminals.push(Shell {
                id,
                pty: Backend::Here(pty),
                quiet_since: None,
                task: Some(crate::tasks::RunningTask::new(
                    task.label.clone(),
                    resolved_cwd,
                    task.matchers.clone(),
                )),
            });
            session.status = Some(format!("Running task `{}`", task.label));
        }
        Err(error) => {
            let program = pty_cmd.program.to_string_lossy().into_owned();
            let reason = format!("{program}: {error}");
            session.append_output("task", &format!("Failed `{}`: {reason}", task.label));
            session.terminal_failed(id, &reason);
        }
    }
}

/// The commands this frontend implements, for the command palette.
///
/// Only the commands the core cannot run on its own, because they need the
/// language-server client or other resources in this frontend. The core cannot
/// know which forwarded commands a frontend implements, so each frontend lists
/// its own. This keeps the palette from offering a command such as `Go to
/// References` that would only report "not implemented yet".
pub fn frontend_commands() -> Vec<deco_editor::commands::PaletteEntry> {
    [
        ("editor.action.showHover", "Show Hover"),
        ("editor.action.revealDefinition", "Go to Definition"),
        ("editor.action.goToReferences", "Go to References"),
        ("editor.action.rename", "Rename Symbol"),
        ("editor.action.quickFix", "Quick Fix"),
        ("workbench.action.gotoSymbol", "Go to Symbol in Editor"),
        ("workbench.action.selectTheme", "Color Theme"),
        ("editor.action.triggerSuggest", "Trigger Suggest"),
        ("editor.action.formatDocument", "Format Document"),
        ("editor.action.formatSelection", "Format Selection"),
        ("workbench.action.quickOpen", "Go to File"),
        ("workbench.action.findInFiles", "Find in Files"),
        ("workbench.action.replaceInFiles", "Replace in Files"),
        ("workbench.action.tasks.build", "Tasks: Run Build Task"),
        ("workbench.action.tasks.test", "Tasks: Run Test Task"),
        ("workbench.action.tasks.runTask", "Tasks: Run Task"),
        (
            "deco.extensions.forgetPermission",
            "Extensions: Forget a Permission Decision",
        ),
    ]
    .iter()
    .map(|(id, title)| deco_editor::commands::PaletteEntry::new(id, title))
    .collect()
}

/// Tells the session how much of the terminal is text.
///
/// The remainder is chrome: the status bar, and the find bar when it is open.
/// This must be recomputed whenever the terminal or the find bar changes size,
/// or the last line of the file is hidden under the bar.
fn resize(session: &mut Session, width: u16, height: u16) {
    let height = height as usize;
    let text_height = height.saturating_sub(render::chrome_height(session, height));
    session.resize(width as usize, text_height);
}

/// The character a chord types, if it types one.
///
/// Mirrors the rule in `Session::handle_chord`: an unmodified printable key
/// inserts itself, and a key with Ctrl, Alt or Meta is a command. The rule is
/// duplicated rather than exposed from the core. The core decides what a key
/// *does*; this only needs the typed character to narrow the completion list.
fn printable(chord: &deco_keymap::keys::Chord) -> Option<char> {
    use deco_keymap::keys::Key;
    match chord.key {
        Key::Char(c) if !chord.modifiers.ctrl && !chord.modifiers.alt && !chord.modifiers.meta => {
            if chord.modifiers.shift {
                c.to_uppercase().next()
            } else {
                Some(c)
            }
        }
        _ => None,
    }
}

/// How long to wait on the terminal before checking the language server.
///
/// Language server messages do not arrive through the keyboard, so the loop
/// cannot block on input. 50ms is below the threshold at which a diagnostic
/// appears delayed, and 20 wakeups a second on an idle editor has no measurable
/// cost.
const LSP_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// How often the file tree's shown directories are read again. Two seconds,
/// twice the open-file check: a listing costs more than a `stat`, and a new
/// file in the tree is less urgent than a changed one in the editor.
const TREE_REFRESH_INTERVAL_MS: u64 = 2000;

/// The most directories one tree refresh reads.
const TREE_REFRESH_LIMIT: usize = 64;

/// The indices of the shown directories one refresh pass reads, starting at
/// `from` and wrapping, and where the next pass starts.
///
/// At most [`TREE_REFRESH_LIMIT`]. With fewer shown, every pass reads all of
/// them; with more, each directory is read once every few passes.
fn refresh_batch(shown: usize, from: usize) -> (impl Iterator<Item = usize>, usize) {
    if shown <= TREE_REFRESH_LIMIT {
        return (Box::new(0..shown) as Box<dyn Iterator<Item = usize>>, 0);
    }
    let start = from % shown;
    let batch = (0..TREE_REFRESH_LIMIT).map(move |offset| (start + offset) % shown);
    (Box::new(batch), (start + TREE_REFRESH_LIMIT) % shown)
}

/// The interval while a shell is running in the panel.
const TERMINAL_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Carries out one of the tree's file operations.
///
/// The core has already validated the operation: the name is valid, the path is
/// inside the workspace, and nothing in the listing conflicts. The remaining
/// failures cannot be predicted by checks, such as permissions, a full disk, or
/// another program changing the file first. [`deco_remote::file_ops`] repeats
/// the checks at the moment of the change, on this machine or, in a remote
/// session, on the server's.
///
/// Returns the stamp of what the operation made, for its undo to check.
fn perform(
    operation: &deco_editor::FileOperation,
    remote: Option<&mut deco_remote::Client>,
    root: Option<&Path>,
) -> io::Result<Option<deco_editor::files::Stamp>> {
    let change = change_of(operation);

    // On the remote, the server makes the same checks on its own disk and
    // confines every path to the directory it serves, links included.
    if let Some(client) = remote {
        return client
            .change(&change)
            .map(|stamp| stamp.map(editor_stamp))
            .map_err(|error| io::Error::other(error.to_string()));
    }

    // The session checked that the path is inside the workspace, but without a
    // filesystem it can only compare the path text. A directory replaced by a
    // symlink after the tree listed it resolves elsewhere, and every call below
    // follows the link. `New File` in a `src` that is now a link to `/outside`
    // would therefore write outside the workspace.
    if let Some(root) = root {
        inside_after_links(root, operation.parent().unwrap_or(Path::new("")))?;
    }
    deco_remote::file_ops::apply(&change).map(|stamp| stamp.map(editor_stamp))
}

/// The tree's operation as [`deco_remote::file_ops`] carries it out, on
/// either machine.
fn change_of(operation: &deco_editor::FileOperation) -> deco_remote::file_ops::Change {
    use deco_editor::FileOperation;
    use deco_remote::file_ops::Change;
    let stamp = |stamp: &Option<deco_editor::files::Stamp>| {
        stamp.as_ref().map(|stamp| deco_remote::file_ops::Stamp {
            len: stamp.len,
            modified: stamp.modified,
        })
    };
    match operation {
        FileOperation::CreateFile(path) => Change::CreateFile { path: path.clone() },
        FileOperation::CreateFolder(path) => Change::CreateFolder { path: path.clone() },
        FileOperation::Rename {
            from,
            to,
            expect,
            directory,
        } => Change::Rename {
            from: from.clone(),
            to: to.clone(),
            expect: stamp(expect),
            directory: *directory,
        },
        FileOperation::Delete { path, directory } => Change::Delete {
            path: path.clone(),
            directory: *directory,
        },
        FileOperation::DeleteIfEmpty {
            path,
            directory,
            expect,
        } => Change::DeleteIfEmpty {
            path: path.clone(),
            directory: *directory,
            expect: stamp(expect),
        },
    }
}

fn editor_stamp(stamp: deco_remote::file_ops::Stamp) -> deco_editor::files::Stamp {
    deco_editor::files::Stamp {
        len: stamp.len,
        modified: stamp.modified,
    }
}

/// Resynchronises the tree and the tabs after a mutation reported failure.
///
/// Only for a mutation attempted on this machine. A remote session rejects every
/// mutation before touching either filesystem, and its paths are remote paths,
/// so a local `exists` would report all of them as missing.
fn reconcile_failure(session: &mut Session, lsp: &mut Lsp, operation: &deco_editor::FileOperation) {
    // After any failure, the listing that allowed the operation may be stale.
    // For example, a create rejected because another program took the name
    // means the tree is missing that name, and without a re-read every retry
    // fails the same way. There is no watcher to detect this otherwise.
    if let Some(parent) = operation.parent() {
        session.invalidate_directory(parent);
        // Re-reading the parent does not help if it is no longer a directory.
        // `list_dir` returns an empty listing for an unreadable or
        // non-directory path, so the tree would keep showing an empty folder
        // and every create in it would keep failing. The entry that would
        // correct this is in the listing above, so that listing is re-read too
        // and the cached subtree below is dropped.
        if !parent.is_dir() {
            if let Some(above) = parent.parent() {
                session.invalidate_directory(above);
            }
            session.forget_subtree(parent);
        }
    }

    // Also invalidate a failed rename's *source* and its subtree. A rename
    // usually fails because something changed, possibly including removal of
    // the source. Invalidating only the parent would leave the source's cached
    // listing describing children it may no longer have. If the directory is
    // later recreated under the old name, those stale entries would reappear
    // permanently, because expanding a directory whose listing is already
    // `Known` does not re-read it.
    //
    // Invalidated rather than forgotten, because the source usually still
    // exists. Re-reading it is correct, and discarding its expansion state is
    // not.
    if let deco_editor::FileOperation::Rename { from, .. } = operation {
        session.invalidate_subtree(from);
    }

    reconcile_failed_delete(session, lsp, operation);
}

/// Resynchronises the tree after a mutation on the remote reported failure.
///
/// The tree's listings of the affected directories are read again through
/// the connection. Which entries a failed recursive delete removed is not
/// known here, so the tree's undo history, which may refer to them, is
/// dropped; tabs stay attached, and a save writes the file again.
fn reconcile_remote_failure(
    session: &mut Session,
    lsp: &mut Lsp,
    operation: &deco_editor::FileOperation,
) {
    use deco_editor::FileOperation;
    if let Some(parent) = operation.parent() {
        session.invalidate_directory(parent);
    }
    match operation {
        FileOperation::Rename { from, .. } => session.invalidate_subtree(from),
        FileOperation::Delete { path, directory } => {
            session.invalidate_subtree(path);
            if *directory {
                session.clear_file_undo();
            }
        }
        FileOperation::DeleteIfEmpty { path, .. } => session.invalidate_subtree(path),
        FileOperation::CreateFile(_) | FileOperation::CreateFolder(_) => {}
    }
    lsp.close_deleted(session);
}

/// Resynchronises the tree and the tabs after a delete reported failure.
///
/// `remove_dir_all` can delete part of a tree and then stop, so a failure does
/// not mean nothing was deleted. Everything here is based on what is on disk now
/// rather than on what was requested.
fn reconcile_failed_delete(
    session: &mut Session,
    lsp: &mut Lsp,
    operation: &deco_editor::FileOperation,
) {
    use deco_editor::FileOperation;
    let (path, recursive) = match operation {
        FileOperation::Delete { path, directory } => (path, *directory),
        FileOperation::DeleteIfEmpty { path, .. } => (path, false),
        _ => return,
    };

    // Collect the paths the tree knew *before* anything is invalidated.
    // Invalidating resets those listings to "not read yet", so a scan afterwards
    // would find nothing to check, and only open tabs could trigger the
    // barrier below.
    let known: Vec<PathBuf> = if recursive {
        session.known_paths_under(path)
    } else {
        Vec::new()
    };

    // Invalidate the subtree as well. The directory itself may survive, and
    // re-reading only its parent would leave its own listing, and every
    // expanded listing below it, describing files that no longer exist.
    session.invalidate_subtree(path);

    // Only a recursive delete can partially succeed. `remove_file` and
    // `remove_dir` either succeed or do not. Even a recursive failure may have
    // deleted nothing, for example a `PermissionDenied` on the directory itself.
    // The barrier is therefore raised on *evidence* rather than on the error
    // kind: a path the tree knew about, or a file an open tab holds, no longer
    // exists.
    //
    // The check is limited to what has been read, because the tree only knows
    // directories that were expanded. A file removed from a collapsed directory
    // is not detected here, and neither is the undo it would invalidate. This
    // limitation is accepted to avoid walking the whole workspace on a
    // keystroke.
    let mut anything_went = known
        .iter()
        .any(|known| matches!(known.try_exists(), Ok(false)));

    // Checked per file, because part of a directory may survive and only the
    // disk shows which part.
    for held in session.open_paths_under(path) {
        // `try_exists` rather than `exists`, which returns `false` for a file it
        // cannot stat. The permission problem that stopped the delete can also
        // hide a file that still exists, and its tab must not be detached. Only
        // a definite `false` detaches; an error leaves the tab attached.
        if matches!(held.try_exists(), Ok(false)) {
            anything_went = true;
            session.detach_tabs_under(&held);
        }
    }
    if recursive && anything_went {
        session.clear_file_undo();
    }
    lsp.close_deleted(session);
}

/// Rejects a directory that resolves outside `root` once symlinks are followed.
///
/// `canonicalize` turns the session's text-based check into a check of where
/// the path actually leads. This covers the common case of a link in the
/// workspace created by a build or a package manager. It does not cover a race:
/// an ancestor can still be replaced between this check and the operation.
/// Preventing that requires `openat` with `O_NOFOLLOW` and a directory handle
/// per component, which the standard library does not provide on any platform.
/// `docs/files.md` documents this window next to the related rename window.
fn inside_after_links(root: &Path, dir: &Path) -> io::Result<()> {
    let real_root = std::fs::canonicalize(root)?;
    let real_dir = std::fs::canonicalize(dir)?;
    if real_dir.starts_with(&real_root) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "{} leads outside the workspace — something replaced a directory \
             with a link to {}",
            dir.display(),
            real_dir.display()
        ),
    ))
}

/// Answers every directory listing the file tree is waiting on.
///
/// A loop rather than one listing, because the tree requests one at a time and
/// each answer can produce the next request. Revealing `src/deep/main.rs` needs
/// `src` before the tree can request `src/deep`. Bounded by [`files::MAX_DEPTH`]
/// so a self-referencing symlink cannot cause an endless loop, the same guard
/// the walk uses.
fn fill_tree(
    session: &mut Session,
    root: &Path,
    remote: Option<&mut deco_remote::Client>,
) -> Result<()> {
    let mut remote = remote;
    for _ in 0..crate::files::MAX_DEPTH {
        let Some(dir) = session.directory_wanted() else {
            return Ok(());
        };
        let entries = match remote.as_mut() {
            // One directory at a time, with each entry's kind, so an empty
            // folder, which a file listing cannot show, is in the tree.
            Some(client) if client.serves("fs.dir") => {
                match client.read_directory(&dir.display().to_string()) {
                    Ok(listed) => crate::files::remote_dir(root, &dir, &listed, &session.settings),
                    Err(error) => {
                        session.status = Some(format!("could not list the remote: {error}"));
                        Vec::new()
                    }
                }
            }
            // An older server lists only the whole workspace, so a
            // directory's contents are derived from that listing, without
            // the empty folders it cannot show.
            Some(client) => match client.list() {
                Ok(files) => remote_children(&files, root, &dir),
                Err(error) => {
                    session.status = Some(format!("could not list the remote: {error}"));
                    // Filled empty rather than left pending. Otherwise the tree
                    // requests the same unreachable directory on every keystroke.
                    Vec::new()
                }
            },
            None => crate::files::list_dir(root, &dir, &session.settings),
        };
        session.fill_directory(&dir, entries);
    }
    Ok(())
}

/// What `dir` directly contains, out of a flat list of every file under `root`.
///
/// Directories are inferred from the paths because a flat listing contains only
/// files. Every path with another component after `dir/` implies a directory
/// that the tree must be able to show and expand.
fn remote_children(files: &[String], root: &Path, dir: &Path) -> Vec<deco_editor::explorer::Entry> {
    let prefix = match dir.strip_prefix(root) {
        Ok(rest) if rest.as_os_str().is_empty() => String::new(),
        Ok(rest) => format!("{}/", rest.to_string_lossy().replace('\\', "/")),
        Err(_) => return Vec::new(),
    };

    let mut names: Vec<deco_editor::explorer::Entry> = Vec::new();
    for file in files {
        let file = file.replace('\\', "/");
        let Some(rest) = file.strip_prefix(&prefix) else {
            continue;
        };
        let (name, is_dir) = match rest.split_once('/') {
            Some((head, _)) => (head, true),
            None if rest.is_empty() => continue,
            None => (rest, false),
        };
        if !names.iter().any(|entry| entry.name == name) {
            names.push(if is_dir {
                deco_editor::explorer::Entry::dir(name)
            } else {
                deco_editor::explorer::Entry::file(name)
            });
        }
    }
    names
}

/// The directory to hand a language server as its workspace root.
///
/// The file's own directory, because deco has no concept of an open folder. A
/// server given an unsuitable root indexes the wrong tree. A server given no
/// root falls back to single-file mode, which is worse than a narrow directory.
fn workspace_root(path: Option<&Path>) -> Option<PathBuf> {
    let path = path?;
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    absolute.parent().map(Path::to_path_buf)
}

/// Resolves a typed path.
///
/// `~` is expanded, and a relative path is resolved against the workspace root:
/// the directory the editor was started in or the directory of the file it was
/// started with, the same root quick open walks. Resolving against the process's
/// working directory instead would make a path work only when deco was launched
/// from the project directory.
///
/// An absolute path is returned unchanged, so callers that already have one
/// (quick open, search results, a go-to-definition jump) can also use this.
///
/// `home` and `cwd` are parameters rather than read here, so tests can use
/// directories they control instead of those on the test machine.
///
/// The working directory is the fallback for a session started with no file,
/// for example `deco` with no arguments, then `ctrl+s` and a name. Without the
/// fallback, a relative path from here would reach [`Session::rename_to`] as the
/// document's path and never compare equal to the absolute path produced by
/// every other way of opening the same file. Saving an untitled buffer as
/// `notes.txt` and then choosing `notes.txt` from quick open would open it
/// twice, in two buffers with separate undo histories. `deco::startup::absolute`
/// prevents the same bug for a path on the command line.
#[cfg(test)]
fn resolve_path(
    typed: &Path,
    started_with: Option<&Path>,
    home: Option<&Path>,
    cwd: Option<&Path>,
) -> PathBuf {
    resolve_path_in_workspace(typed, None, started_with, home, cwd)
}

fn resolve_path_in_workspace(
    typed: &Path,
    tree_root: Option<&Path>,
    started_with: Option<&Path>,
    home: Option<&Path>,
    cwd: Option<&Path>,
) -> PathBuf {
    let text = typed.to_string_lossy();
    if let Some(rest) = text.strip_prefix('~') {
        if rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\') {
            if let Some(home) = home {
                // `trim_start_matches` rather than `join`, because joining an
                // absolute `/notes.txt` onto the home directory discards it.
                return home.join(rest.trim_start_matches(['/', '\\']));
            }
        }
    }
    if typed.is_absolute() {
        return typed.to_path_buf();
    }
    match tree_root
        .map(Path::to_path_buf)
        .or_else(|| workspace_root(started_with))
        .or_else(|| cwd.map(Path::to_path_buf))
    {
        Some(root) => root.join(typed),
        // Neither a workspace nor a readable working directory. The path is
        // returned as typed.
        None => typed.to_path_buf(),
    }
}

/// Every directory that may hold installed extensions.
///
/// deco's own and VS Code's, so a theme installed for VS Code is offered without
/// being copied. Settings are also read from VS Code in the same one-way manner.
fn extension_roots() -> Vec<PathBuf> {
    let env = deco_config::paths::Env::from_process();
    let layout = deco_config::paths::Layout::host();
    [
        deco_config::paths::ConfigPaths::deco(&env, layout),
        deco_config::paths::ConfigPaths::vscode(&env, layout),
    ]
    .into_iter()
    .flatten()
    .map(|paths| paths.extensions)
    .collect()
}

/// Loads the theme a picker chose, built-in or from a file.
///
/// The label is enough for a built-in; a contributed theme needs its file, whose
/// `include` chain `deco-theme` follows.
fn load_theme(
    label: &str,
    path: Option<&Path>,
) -> std::result::Result<deco_theme::ColorTheme, String> {
    match path {
        Some(path) => deco_theme::ColorTheme::load_from_file(path)
            .map_err(|error| format!("could not load `{label}`: {error}")),
        None => deco_theme::defaults::builtin(label)
            .ok_or_else(|| format!("`{label}` is not a theme deco ships with")),
    }
}

/// Writes `contents` to `path`, describing the failure in a form fit to show.
fn write_file(
    path: &Path,
    contents: &str,
    encoding: deco_encoding::Encoding,
) -> std::result::Result<(), String> {
    crate::text_file::write(path, contents, encoding)
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// Writes the open document to disk.
///
/// **Only to its own path.** This previously fell back to the file deco was
/// started with when the document had no path. That was correct with a single
/// document but caused a silent overwrite once tabs were added, because an
/// untitled tab and the started-with file are different documents. The
/// parameter was removed rather than left unused, so no write can target the
/// wrong file.
///
/// A document with no path does not reach here, because [`Session`] turns
/// `ctrl+s` into the save-as prompt. The arm remains as a guard rather than a
/// `panic!`.
///
/// A local file that changed on disk since deco last read or wrote it is not
/// overwritten by an automatic save (`asked` false), and only by the second of
/// two saves the user asked for. Returns whether the file was written.
fn save(
    session: &mut Session,
    remote: Option<&mut deco_remote::Client>,
    disk: &mut crate::disk::DiskWatch,
    config_paths: Option<&deco_config::paths::ConfigPaths>,
    extension_roots: &[PathBuf],
    asked: bool,
) -> Result<bool> {
    let Some(path) = session.document.path.clone() else {
        session.status = Some("This document has no filename yet".to_owned());
        return Ok(false);
    };

    // A failed remote write is reported and is *not* fatal. The connection can
    // drop while the editor keeps the text and can retry. A failed local write
    // remains fatal, so the editor never reports "saved" when the write failed.
    if let Some(client) = remote {
        session.prepare_save(0);
        let name = path.display().to_string();
        return match client.write(&name, &session.save_contents()) {
            Ok(()) => {
                session.mark_saved();
                session.status = Some(format!("Saved {name} on the remote"));
                Ok(true)
            }
            Err(error) => {
                session.status = Some(format!("could not save {name}: {error}"));
                Ok(false)
            }
        };
    }

    let refused = if asked {
        !disk.may_overwrite(&path)
    } else {
        disk.changed_since_known(&path)
    };
    if refused {
        session.status = Some(format!(
            "{} changed on disk since deco read it. {}",
            path.display(),
            if asked {
                "Save again to overwrite it, or use Revert File to load it"
            } else {
                "It was not saved automatically; save it to overwrite it"
            }
        ));
        return Ok(false);
    }
    if config_paths.is_some_and(|paths| paths.settings == path || paths.keybindings == path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    session.prepare_save(0);
    let contents = session.save_contents();
    // An encoding that cannot hold the text is reported rather than fatal:
    // nothing was written, and the text is still in the editor.
    if let Err(error) = crate::text_file::write(&path, &contents, session.document.encoding) {
        if error.kind() == std::io::ErrorKind::InvalidData {
            session.status = Some(format!("{}: {error}", path.display()));
            return Ok(false);
        }
        return Err(error).with_context(|| format!("could not write {}", path.display()));
    }
    disk.remember(&path);
    session.mark_saved();
    session.status = Some(format!("Saved {}", path.display()));
    reload_saved_config(session, &path, &contents, config_paths, extension_roots);
    Ok(true)
}

/// Applies changes immediately when `settings.json` or `keybindings.json` is saved.
fn reload_saved_config(
    session: &mut Session,
    path: &Path,
    contents: &str,
    config_paths: Option<&deco_config::paths::ConfigPaths>,
    extension_roots: &[PathBuf],
) {
    let Some(paths) = config_paths else {
        return;
    };
    if path == paths.settings {
        match session.reload_user_settings(contents) {
            Ok(theme_name) => {
                let wanted = theme_name.as_deref().unwrap_or("Default Dark Modern");
                if session.theme.name != wanted {
                    let available = crate::themes::list(extension_roots);
                    let theme_path = available
                        .iter()
                        .find(|entry| entry.label == wanted)
                        .and_then(|entry| entry.path.as_deref());
                    match load_theme(wanted, theme_path) {
                        Ok(theme) => {
                            session.theme = theme;
                        }
                        Err(error) => {
                            session.problems.push(error.clone());
                            session.status = Some(error);
                            return;
                        }
                    }
                }
                session.status = Some("Saved settings.json and reloaded settings".to_owned());
            }
            Err(error) => {
                let message = format!("settings.json: {error}");
                session.problems.push(message);
                session.status = Some(format!("Saved settings.json, with error: {error}"));
            }
        }
    } else if path == paths.keybindings {
        let problems = session.reload_user_keybindings(contents);
        if problems.is_empty() {
            session.status = Some("Saved keybindings.json and reloaded keybindings".to_owned());
        } else {
            session.status = Some(format!("Saved keybindings.json, with {}", problems[0]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use deco_theme::Rgba;

    /// The guard's drop and the panic hook both give the terminal back; the
    /// record says what to give back, and only the first to read it does.
    #[test]
    fn what_was_taken_is_given_back_once() {
        TAKEN.store(SCREEN_AND_MOUSE, Ordering::SeqCst);
        assert_eq!(take_record(), Some(true), "the screen and the mouse");
        assert_eq!(take_record(), None, "already given back");

        TAKEN.store(SCREEN, Ordering::SeqCst);
        assert_eq!(take_record(), Some(false), "the screen alone");
        assert_eq!(take_record(), None);
    }

    /// The size and modification time of the file at `path`, as an undo
    /// records it.
    fn stamp_of(path: &Path) -> Option<deco_editor::files::Stamp> {
        deco_remote::file_ops::Stamp::of(path).map(editor_stamp)
    }

    /// A scratch directory of this test's own.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("deco-perform-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        dir
    }

    #[test]
    fn a_tree_refresh_reads_everything_shown_over_successive_passes() {
        let (batch, next) = refresh_batch(3, 0);
        assert_eq!(batch.collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(next, 0);

        let shown = TREE_REFRESH_LIMIT + 10;
        let mut from = 0;
        let mut seen = vec![0usize; shown];
        for _ in 0..2 {
            let (batch, next) = refresh_batch(shown, from);
            for index in batch {
                seen[index] += 1;
            }
            from = next;
        }
        assert!(seen.iter().all(|&count| count >= 1), "{seen:?}");
        // A list that shrank since the last pass still starts inside it.
        let (batch, _) = refresh_batch(shown, shown * 3 + 5);
        assert!(batch.into_iter().all(|index| index < shown));
    }

    #[test]
    fn creating_a_file_that_appeared_since_the_check_does_not_truncate_it() {
        let dir = scratch("create");
        let path = dir.join("taken.rs");
        std::fs::write(&path, "someone else got here first\n").unwrap();

        // The tree's listing showed this name as free, but the file exists.
        let error = perform(
            &deco_editor::FileOperation::CreateFile(path.clone()),
            None,
            Some(&dir),
        )
        .expect_err("creating over an existing file must fail");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "someone else got here first\n",
            "the file that was already there is untouched"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renaming_onto_an_existing_file_is_refused_rather_than_overwriting() {
        let dir = scratch("rename");
        let from = dir.join("a.rs");
        let to = dir.join("b.rs");
        std::fs::write(&from, "moving\n").unwrap();
        std::fs::write(&to, "in the way\n").unwrap();

        let error = perform(
            &deco_editor::FileOperation::Rename {
                from: from.clone(),
                to: to.clone(),
                expect: None,
                directory: false,
            },
            None,
            Some(&dir),
        )
        .expect_err("a rename must not replace a file");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "in the way\n");
        assert!(from.exists(), "and the source is still there");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn create_rename_and_delete_do_what_they_say() {
        let dir = scratch("roundtrip");
        let made = dir.join("new.rs");
        perform(
            &deco_editor::FileOperation::CreateFile(made.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        assert!(made.is_file());
        assert_eq!(std::fs::read_to_string(&made).unwrap(), "");

        let moved = dir.join("moved.rs");
        perform(
            &deco_editor::FileOperation::Rename {
                from: made.clone(),
                to: moved.clone(),
                expect: None,
                directory: false,
            },
            None,
            Some(&dir),
        )
        .unwrap();
        assert!(!made.exists() && moved.is_file());

        perform(
            &deco_editor::FileOperation::Delete {
                path: moved.clone(),
                directory: false,
            },
            None,
            Some(&dir),
        )
        .unwrap();
        assert!(!moved.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoing_a_create_refuses_once_the_file_has_content() {
        let dir = scratch("undo-create");
        let path = dir.join("new.rs");
        perform(
            &deco_editor::FileOperation::CreateFile(path.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        // Created, then edited and saved.
        std::fs::write(&path, "fn main() {}\n").unwrap();

        perform(
            &deco_editor::FileOperation::DeleteIfEmpty {
                path: path.clone(),
                directory: false,
                expect: None,
            },
            None,
            Some(&dir),
        )
        .expect_err("undoing the create must not take the contents with it");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "fn main() {}\n",
            "the work is still there"
        );

        // A file that is still empty is deleted.
        let untouched = dir.join("untouched.rs");
        perform(
            &deco_editor::FileOperation::CreateFile(untouched.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        perform(
            &deco_editor::FileOperation::DeleteIfEmpty {
                path: untouched.clone(),
                directory: false,
                expect: None,
            },
            None,
            Some(&dir),
        )
        .unwrap();
        assert!(!untouched.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoing_a_new_folder_refuses_once_it_holds_anything() {
        let dir = scratch("undo-folder");
        let made = dir.join("pkg");
        perform(
            &deco_editor::FileOperation::CreateFolder(made.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        std::fs::write(made.join("mod.rs"), "pub fn x() {}\n").unwrap();

        perform(
            &deco_editor::FileOperation::DeleteIfEmpty {
                path: made.clone(),
                directory: true,
                expect: None,
            },
            None,
            Some(&dir),
        )
        .expect_err("undoing the create must not recursively delete a tree");
        assert!(
            made.join("mod.rs").is_file(),
            "the file added since is still there"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rename_will_not_replace_a_dangling_symlink() {
        let dir = scratch("dangling");
        let from = dir.join("real.rs");
        std::fs::write(&from, "moving\n").unwrap();
        let to = dir.join("link.rs");
        // A dangling symlink. `exists` returns false for it, and the tree does
        // not show it.
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("nowhere.rs"), &to).unwrap();
        #[cfg(not(unix))]
        {
            let _ = &to;
            return;
        }

        #[cfg(unix)]
        {
            assert!(!to.exists(), "the premise: it looks absent");
            perform(
                &deco_editor::FileOperation::Rename {
                    from: from.clone(),
                    to: to.clone(),
                    expect: None,
                    directory: false,
                },
                None,
                Some(&dir),
            )
            .expect_err("a rename must not silently remove a symlink");
            assert!(
                std::fs::symlink_metadata(&to).is_ok(),
                "the link is still there"
            );
            assert!(from.exists(), "and so is the file that was to move");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(unix)]
    fn a_symlinked_directory_cannot_be_used_to_write_outside_the_workspace() {
        let dir = scratch("escape");
        let workspace = dir.join("workspace");
        let outside = dir.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::create_dir_all(&workspace).unwrap();
        // `src` was a directory when the tree listed it; it is a link now.
        std::os::unix::fs::symlink(&outside, workspace.join("src")).unwrap();

        // The session's text-based check passes: the path is inside the workspace.
        let wanted = workspace.join("src").join("planted.rs");
        assert!(wanted.starts_with(&workspace));

        perform(
            &deco_editor::FileOperation::CreateFile(wanted),
            None,
            Some(&workspace),
        )
        .expect_err("a link out of the workspace must not be written through");
        assert!(
            !outside.join("planted.rs").exists(),
            "and nothing was written where it led"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoing_a_rename_refuses_once_something_else_holds_the_name() {
        let dir = scratch("undo-rename");
        let from = dir.join("a.rs");
        let to = dir.join("b.rs");
        std::fs::write(&from, "mine\n").unwrap();
        perform(
            &deco_editor::FileOperation::Rename {
                from: from.clone(),
                to: to.clone(),
                expect: None,
                directory: false,
            },
            None,
            Some(&dir),
        )
        .unwrap();
        let stamp = stamp_of(&to).expect("it is there");

        // Another program removes `b.rs` and puts a different file in its
        // place. Undoing the rename must not move the new file.
        std::fs::remove_file(&to).unwrap();
        std::fs::write(&to, "somebody else's, and longer\n").unwrap();

        perform(
            &deco_editor::FileOperation::Rename {
                from: to.clone(),
                to: from.clone(),
                expect: Some(stamp),
                directory: false,
            },
            None,
            Some(&dir),
        )
        .expect_err("the file that was renamed is not there any more");
        assert_eq!(
            std::fs::read_to_string(&to).unwrap(),
            "somebody else's, and longer\n",
            "and it was left where it was"
        );
        assert!(!from.exists(), "nor was anything put back");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoing_a_rename_works_when_the_file_is_still_the_one_that_moved() {
        let dir = scratch("undo-rename-ok");
        let from = dir.join("a.rs");
        let to = dir.join("b.rs");
        std::fs::write(&from, "mine\n").unwrap();
        perform(
            &deco_editor::FileOperation::Rename {
                from: from.clone(),
                to: to.clone(),
                expect: None,
                directory: false,
            },
            None,
            Some(&dir),
        )
        .unwrap();

        perform(
            &deco_editor::FileOperation::Rename {
                from: to.clone(),
                to: from.clone(),
                expect: stamp_of(&to),
                directory: false,
            },
            None,
            Some(&dir),
        )
        .expect("nothing touched it, so the undo goes through");
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "mine\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn undoing_a_create_refuses_once_something_else_holds_the_name() {
        let dir = scratch("undo-create-swapped");
        let made = dir.join("new.rs");
        perform(
            &deco_editor::FileOperation::CreateFile(made.clone()),
            None,
            Some(&dir),
        )
        .unwrap();
        let stamp = stamp_of(&made).expect("it is there");

        // Removed and replaced by a *different* empty file, which emptiness
        // alone cannot distinguish.
        std::fs::remove_file(&made).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(10));
        std::fs::File::create(&made).unwrap();

        let refused = perform(
            &deco_editor::FileOperation::DeleteIfEmpty {
                path: made.clone(),
                directory: false,
                expect: Some(stamp),
            },
            None,
            Some(&dir),
        );
        // On a filesystem whose timestamps are too coarse to distinguish the
        // two, the delete succeeds. The stamp is a heuristic, not proof, so the
        // test only asserts when the delete was rejected.
        if refused.is_err() {
            assert!(made.exists(), "the replacement was left alone");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Answers every listing the tree is waiting on, from the real disk.
    fn read_tree(session: &mut Session, root: &Path) {
        for _ in 0..crate::files::MAX_DEPTH {
            let Some(wanted) = session.directory_wanted() else {
                return;
            };
            let entries = crate::files::list_dir(root, &wanted, &session.settings);
            session.fill_directory(&wanted, entries);
        }
    }

    #[test]
    fn a_rename_refuses_a_source_that_is_no_longer_what_was_shown() {
        let dir = scratch("rename-type");
        let was_a_dir = dir.join("d");
        // The tree read a directory, which has since been replaced by a file.
        std::fs::write(&was_a_dir, "not a directory any more\n").unwrap();

        perform(
            &deco_editor::FileOperation::Rename {
                from: was_a_dir.clone(),
                to: dir.join("renamed"),
                expect: None,
                directory: true,
            },
            None,
            Some(&dir),
        )
        .expect_err("what the tree showed is not what is there");
        assert!(
            was_a_dir.is_file() && !dir.join("renamed").exists(),
            "and nothing was moved"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_parent_that_stopped_being_a_directory_is_forgotten() {
        let dir = scratch("stale-parent");
        let inner = dir.join("d");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("a.rs"), "a\n").unwrap();

        let mut session = Session::new(
            deco_config::Settings::with_defaults(),
            None,
            deco_keymap::binding::Platform::Linux,
        );
        session.resize(100, 30);
        session.set_workspace_root(&dir);
        read_tree(&mut session, &dir);
        session.run("workbench.files.action.focusFilesExplorer", None, 0);
        session.run("list.expand", None, 0);
        read_tree(&mut session, &dir);
        assert!(session
            .known_paths_under(&inner)
            .contains(&inner.join("a.rs")));

        // `d` becomes a file. Creating in it fails, and re-reading `d` alone
        // would always return an empty folder.
        std::fs::remove_dir_all(&inner).unwrap();
        std::fs::write(&inner, "now a file\n").unwrap();
        let mut lsp = Lsp::new(&mut session, None);
        reconcile_failure(
            &mut session,
            &mut lsp,
            &deco_editor::FileOperation::CreateFile(inner.join("new.rs")),
        );

        // Checking `d` alone is not sufficient: invalidating it empties what the
        // tree knows either way, and `list_dir` would keep returning an empty
        // folder. The listing *above* must be re-read so that `d` is no longer
        // shown as a directory.
        read_tree(&mut session, &dir);
        let row = session
            .explorer()
            .and_then(|e| e.rows().into_iter().find(|r| r.path == inner))
            .expect("it is still listed, as something");
        assert!(
            !row.is_dir,
            "the tree must stop showing a path as a folder once it is a file"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_rename_makes_the_tree_re_read_its_source() {
        // Tests the frontend path, not just the model. A failed rename must call
        // `invalidate_subtree`, or the source directory keeps showing children
        // it may no longer have.
        let dir = scratch("failed-rename");
        let inner = dir.join("d");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("old.rs"), "old\n").unwrap();

        let mut session = Session::new(
            deco_config::Settings::with_defaults(),
            None,
            deco_keymap::binding::Platform::Linux,
        );
        session.resize(100, 30);
        session.set_workspace_root(&dir);
        read_tree(&mut session, &dir);
        session.run("workbench.files.action.focusFilesExplorer", None, 0);
        session.run("list.expand", None, 0);
        read_tree(&mut session, &dir);
        assert!(
            session
                .known_paths_under(&inner)
                .contains(&inner.join("old.rs")),
            "the tree has read `d`"
        );
        assert_eq!(session.directory_wanted(), None, "and wants nothing");

        // The rename fails because `d` was removed.
        std::fs::remove_dir_all(&inner).unwrap();
        let mut lsp = Lsp::new(&mut session, None);
        reconcile_failure(
            &mut session,
            &mut lsp,
            &deco_editor::FileOperation::Rename {
                from: inner.clone(),
                to: dir.join("renamed"),
                expect: None,
                directory: false,
            },
        );

        // Check the *source's* listing specifically. Invalidating only the
        // parent would pass a looser assertion without testing this fix.
        assert!(
            session.known_paths_under(&inner).is_empty(),
            "the source's own listing must be asked for again rather than \
             believed: {:?}",
            session.known_paths_under(&inner)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_partial_delete_raises_the_barrier_from_what_the_tree_knew() {
        // The barrier uses what the tree had *read* as evidence, so a partial
        // delete must be detected even when no tab was open on any of it.
        // Taking the snapshot after invalidating the subtree previously
        // disabled this check.
        let dir = scratch("partial-evidence");
        let inner = dir.join("d");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("a.rs"), "a\n").unwrap();
        std::fs::write(inner.join("b.rs"), "b\n").unwrap();

        let mut session = Session::new(
            deco_config::Settings::with_defaults(),
            None,
            deco_keymap::binding::Platform::Linux,
        );
        session.resize(100, 30);
        session.set_workspace_root(&dir);
        read_tree(&mut session, &dir);

        // An undoable operation, recorded before `d` is read, because creating
        // invalidates the directory the new entry is in.
        session.run("workbench.files.action.focusFilesExplorer", None, 0);
        let deco_editor::Outcome::FileOperation(created) = session.create_in_tree("kept.rs", false)
        else {
            panic!("expected a create");
        };
        session.file_operation_done(&created);
        std::fs::write(dir.join("kept.rs"), "").unwrap();
        read_tree(&mut session, &dir);

        // Open `d` so the tree reads what is in it.
        session.run("workbench.files.action.focusFilesExplorer", None, 0);
        while session
            .explorer()
            .and_then(|e| e.selection())
            .map(|row| row.name != "d")
            .unwrap_or(false)
        {
            session.run("list.focusDown", None, 0);
        }
        session.run("list.expand", None, 0);
        read_tree(&mut session, &dir);
        assert!(
            session
                .known_paths_under(&inner)
                .contains(&inner.join("a.rs")),
            "the tree read `d`, so it knows what was in it"
        );
        assert!(
            session.can_undo_file_operation(),
            "and the create is undoable"
        );

        // A recursive delete that removed one child and then stopped. No tab
        // was open on any of it.
        std::fs::remove_file(inner.join("a.rs")).unwrap();
        let mut lsp = Lsp::new(&mut session, None);
        reconcile_failed_delete(
            &mut session,
            &mut lsp,
            &deco_editor::FileOperation::Delete {
                path: inner.clone(),
                directory: true,
            },
        );

        assert!(
            !session.can_undo_file_operation(),
            "part of the tree went, so the earlier undos describe a state that \
             never existed"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_remote_directorys_contents_come_out_of_the_flat_listing() {
        // The `fs.list` response: every file, relative to the workspace.
        let files = vec![
            "Cargo.toml".to_owned(),
            "src/main.rs".to_owned(),
            "src/deep/mod.rs".to_owned(),
            "src/deep/inner/x.rs".to_owned(),
        ];
        let root = Path::new("/remote/w");

        let mut top: Vec<String> = remote_children(&files, root, root)
            .into_iter()
            .map(|e| format!("{}{}", e.name, if e.is_dir { "/" } else { "" }))
            .collect();
        top.sort();
        assert_eq!(
            top,
            ["Cargo.toml", "src/"],
            "a directory is implied by its files"
        );

        let mut inner: Vec<String> = remote_children(&files, root, &root.join("src"))
            .into_iter()
            .map(|e| format!("{}{}", e.name, if e.is_dir { "/" } else { "" }))
            .collect();
        inner.sort();
        assert_eq!(
            inner,
            ["deep/", "main.rs"],
            "named once, not once per file inside it"
        );
    }

    #[test]
    fn a_directory_outside_the_remote_workspace_has_no_children() {
        let files = vec!["a.rs".to_owned()];
        assert!(
            remote_children(&files, Path::new("/remote/w"), Path::new("/elsewhere")).is_empty()
        );
    }

    /// An absolute path made of `parts`, on any platform.
    ///
    /// Not a literal `/w/src/main.rs`, which is absolute on Unix and **relative**
    /// on Windows, where a root needs a drive letter or a UNC prefix. A hard-coded
    /// path would make the test depend on the host rather than on [`resolve_path`].
    fn absolute(parts: &[&str]) -> PathBuf {
        let mut path = std::env::current_dir().expect("a working directory");
        for part in parts {
            path.push(part);
        }
        path
    }

    /// A session whose `settings.json` contains `keys`.
    fn configured(json: &str) -> Session {
        let mut settings = deco_config::Settings::with_defaults();
        settings
            .load_layer(deco_config::Scope::User, json)
            .expect("valid settings");
        let mut session = Session::new(settings, None, deco_keymap::binding::Platform::Linux);
        session.open(PathBuf::from("/w/a.rs"), "fn main() {}\n");
        session
    }

    // ---- files.autoSave ---------------------------------------------------

    /// Settings with `files.autoSave` set to `value`.
    fn auto_save(value: &str) -> deco_config::EditorSettings {
        let mut settings = deco_config::Settings::with_defaults();
        settings
            .load_layer(
                deco_config::Scope::User,
                &format!(r#"{{"files.autoSave": "{value}", "files.autoSaveDelay": 500}}"#),
            )
            .expect("valid settings");
        deco_config::EditorSettings::resolve(&settings, None)
    }

    #[test]
    fn off_never_saves_however_long_the_idle() {
        let settings = auto_save("off");
        assert!(!auto_save_due(&settings, 60_000, true));
    }

    #[test]
    fn after_delay_saves_once_the_delay_has_passed() {
        let settings = auto_save("afterDelay");
        assert!(!auto_save_due(&settings, 499, true), "not yet");
        assert!(auto_save_due(&settings, 500, true), "on the boundary");
        assert!(auto_save_due(&settings, 5_000, true));
    }

    #[test]
    fn a_clean_document_is_never_saved() {
        // Otherwise an idle editor would rewrite the same bytes repeatedly and
        // change the modification time, which other tools watch.
        let settings = auto_save("afterDelay");
        assert!(!auto_save_due(&settings, 60_000, false));
    }

    #[test]
    fn the_delay_cannot_be_set_to_zero() {
        // Zero would mean a write per keystroke, which the delay exists to
        // prevent.
        let mut settings = deco_config::Settings::with_defaults();
        settings
            .load_layer(
                deco_config::Scope::User,
                r#"{"files.autoSave": "afterDelay", "files.autoSaveDelay": 0}"#,
            )
            .unwrap();
        let resolved = deco_config::EditorSettings::resolve(&settings, None);
        assert!(
            resolved.auto_save_delay >= 100,
            "{}",
            resolved.auto_save_delay
        );
    }

    #[test]
    fn the_focus_values_are_reported_rather_than_silently_ignored() {
        // An unsupported value must be reported rather than silently ignored.
        // It goes in the session's problem list, like an unknown colour theme.
        for value in ["onFocusChange", "onWindowChange"] {
            let problem = auto_save(value)
                .unsupported()
                .unwrap_or_else(|| panic!("{value} should report"));
            assert!(problem.contains(value), "{problem}");
            assert!(problem.contains("not honoured"), "{problem}");
        }
        assert_eq!(auto_save("afterDelay").unsupported(), None);
        assert_eq!(auto_save("off").unsupported(), None);
    }

    #[test]
    fn a_cursor_style_nobody_set_leaves_the_terminals_own_alone() {
        // The terminal's caret is already configured. deco does not replace it
        // with VS Code's default unless the user sets the key.
        assert_eq!(wanted_cursor_style(&configured("{}")), None);
    }

    #[test]
    fn setting_the_style_is_asking_for_it_even_at_its_default_value() {
        // Setting the key applies it regardless of its value. `line` is the
        // default *value*, not an unset key.
        assert_eq!(
            wanted_cursor_style(&configured(r#"{"editor.cursorStyle": "line"}"#)),
            Some(deco_config::CursorStyle::Line)
        );
        assert_eq!(
            wanted_cursor_style(&configured(r#"{"editor.cursorStyle": "block"}"#)),
            Some(deco_config::CursorStyle::Block)
        );
    }

    #[test]
    fn a_language_override_of_the_style_is_honoured() {
        let session = configured(r#"{"[rust]": {"editor.cursorStyle": "underline"}}"#);
        assert_eq!(
            wanted_cursor_style(&session),
            Some(deco_config::CursorStyle::Underline)
        );
    }

    #[test]
    fn the_shapes_a_terminal_does_not_have_collapse_rather_than_being_refused() {
        // DECSCUSR has a bar, a block and an underline, and no thin or hollow
        // variant of any of them.
        use deco_config::CursorStyle;
        assert_eq!(
            to_decscusr(CursorStyle::LineThin),
            to_decscusr(CursorStyle::Line)
        );
        assert_eq!(
            to_decscusr(CursorStyle::BlockOutline),
            to_decscusr(CursorStyle::Block)
        );
        assert_eq!(
            to_decscusr(CursorStyle::UnderlineThin),
            to_decscusr(CursorStyle::Underline)
        );
        assert_ne!(
            to_decscusr(CursorStyle::Line),
            to_decscusr(CursorStyle::Block),
            "the three that do exist stay distinct"
        );
    }

    #[test]
    fn saving_an_untitled_document_writes_nothing() {
        // Regression test for a silent overwrite. `save` previously fell back to
        // the file deco was started with, so `ctrl+n`, a keystroke and `ctrl+s`
        // replaced an unrelated file and reported `Saved a.rs`.
        let dir = std::env::temp_dir().join(format!("deco-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let started_with = dir.join("a.rs");
        std::fs::write(&started_with, "fn main() {}\n").unwrap();

        let mut session = Session::with_defaults();
        session.resize(80, 10);
        session.run("type", Some(&serde_json::json!({ "text": "scratch" })), 0);
        assert!(session.document.path.is_none(), "an untitled document");

        save(
            &mut session,
            None,
            &mut crate::disk::DiskWatch::default(),
            None,
            &[],
            true,
        )
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&started_with).unwrap(),
            "fn main() {}\n",
            "the file deco was started with must be untouched"
        );
        assert!(session.document.dirty, "and nothing was saved");
    }

    #[test]
    fn an_absolute_path_is_left_alone() {
        // Quick open, search results and go-to-definition all pass absolute
        // paths, which must be returned unchanged.
        let target = absolute(&["w", "src", "main.rs"]);
        assert_eq!(
            resolve_path(&target, Some(&absolute(&["elsewhere", "a.rs"])), None, None),
            target
        );
    }

    #[test]
    fn a_relative_path_is_taken_against_the_workspace_root() {
        // Not the process's working directory, so a path means the same thing
        // regardless of where deco was launched.
        assert_eq!(
            resolve_path(
                Path::new("src/main.rs"),
                Some(&absolute(&["w", "notes.txt"])),
                None,
                None
            ),
            absolute(&["w", "src", "main.rs"])
        );
    }

    #[test]
    fn a_tilde_expands_to_the_home_directory() {
        // Use a directory chosen by the test rather than the runner's `$HOME`,
        // so the result does not depend on the machine.
        let home = absolute(&["home", "u"]);
        assert_eq!(
            resolve_path(Path::new("~/notes.txt"), None, Some(&home), None),
            home.join("notes.txt")
        );
        assert_eq!(resolve_path(Path::new("~"), None, Some(&home), None), home);
    }

    #[test]
    fn a_tilde_with_no_home_to_expand_to_is_left_as_typed() {
        // With no home directory, the path is returned as typed rather than
        // expanded to an invented directory.
        assert_eq!(
            resolve_path(Path::new("~/notes.txt"), None, None, None),
            PathBuf::from("~/notes.txt")
        );
    }

    #[test]
    fn a_relative_path_with_no_workspace_falls_back_to_the_working_directory() {
        // Regression test: `deco` with no file, then `ctrl+s` and a name,
        // previously stored the name unresolved. Every other way of opening the
        // same file produces an absolute path, which never compares equal to a
        // relative one. The file was then opened a second time, in a second
        // buffer with a separate undo history, and the last tab saved overwrote
        // the other.
        let cwd = absolute(&["home", "u", "project"]);
        assert_eq!(
            resolve_path(Path::new("notes.txt"), None, None, Some(&cwd)),
            cwd.join("notes.txt")
        );
    }

    #[test]
    fn the_workspace_root_still_wins_over_the_working_directory() {
        // The working directory is only a fallback. A session started with a
        // file resolves against that file's directory, wherever deco was
        // launched from.
        let root = absolute(&["w", "notes.txt"]);
        let cwd = absolute(&["somewhere", "else"]);
        assert_eq!(
            resolve_path(Path::new("a.txt"), Some(&root), None, Some(&cwd)),
            absolute(&["w", "a.txt"])
        );
    }

    #[test]
    fn a_tilde_inside_a_name_is_part_of_the_name() {
        // `~backup` is a file called `~backup`, and `a~b` is not a home directory.
        // Only a leading `~` as a whole component refers to the home directory.
        assert_eq!(
            resolve_path(
                Path::new("~backup"),
                Some(&absolute(&["w", "a.txt"])),
                None,
                None
            ),
            absolute(&["w", "~backup"])
        );
    }

    #[test]
    fn colours_are_converted_to_truecolor() {
        assert_eq!(
            to_crossterm(Rgba::rgb(1, 2, 3)),
            Color::Rgb { r: 1, g: 2, b: 3 }
        );
    }

    #[test]
    fn painting_writes_every_span_and_positions_the_cursor() {
        let frame = Frame {
            rows: vec![crate::render::Row {
                spans: vec![crate::render::Span {
                    text: "hi".to_owned(),
                    fg: Rgba::WHITE,
                    bg: Rgba::BLACK,
                    italic: false,
                }],
            }],
            cursor: Some((3, 0)),
        };
        let mut out: Vec<u8> = Vec::new();
        paint(&mut out, &frame, None).unwrap();
        let written = String::from_utf8_lossy(&out);
        assert!(written.contains("hi"));
        // The cursor is shown again once it has been positioned.
        assert!(written.contains("\u{1b}[?25h"), "cursor was never re-shown");
    }

    #[test]
    fn painting_never_emits_a_span_s_own_escape_sequence() {
        // Regression test for this class of bug, asserted on the output rather than
        // on the substitution. OSC 52 sets the clipboard on every terminal that
        // supports it, and a span's text can come from a file name or a search
        // result that did not pass through the renderer's substitution.
        let frame = Frame {
            rows: vec![crate::render::Row {
                spans: vec![crate::render::Span {
                    text: "\u{1b}]52;c;aGVsbG8=\u{7}\u{1b}[31m".to_owned(),
                    fg: Rgba::WHITE,
                    bg: Rgba::BLACK,
                    italic: false,
                }],
            }],
            cursor: None,
        };
        let mut out: Vec<u8> = Vec::new();
        paint(&mut out, &frame, None).unwrap();

        assert!(
            !out.windows(4).any(|w| w == b"\x1b]52"),
            "an OSC 52 clipboard write reached the terminal"
        );
        assert!(
            !out.windows(5).any(|w| w == b"\x1b[31m"),
            "a colour sequence from the span reached the terminal"
        );
        assert!(!out.contains(&0x07), "a bell reached the terminal");
        // What it should have written instead.
        let written = String::from_utf8_lossy(&out);
        assert!(written.contains("␛]52;c;aGVsbG8=␇"), "{written:?}");
    }

    #[test]
    fn painting_a_frame_with_no_cursor_leaves_it_hidden() {
        let frame = Frame {
            rows: vec![crate::render::Row::default()],
            cursor: None,
        };
        let mut out: Vec<u8> = Vec::new();
        paint(&mut out, &frame, None).unwrap();
        assert!(!String::from_utf8_lossy(&out).contains("\u{1b}[?25h"));
    }

    #[test]
    fn saving_an_untitled_document_says_so_instead_of_failing_silently() {
        let mut session = Session::with_defaults();
        save(
            &mut session,
            None,
            &mut crate::disk::DiskWatch::default(),
            None,
            &[],
            true,
        )
        .unwrap();
        assert!(session.status.as_deref().unwrap().contains("no filename"));
    }
}
