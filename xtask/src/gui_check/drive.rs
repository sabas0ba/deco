//! The half of the GUI check that runs inside the container.
//!
//! It starts Xvfb and the editor, sends the scenario's input with xdotool,
//! and writes what it observes to the output directory:
//!
//! - `NN-name.png`: each `shot`, cut to the editor's window;
//! - `workspace/`: the workspace as the editor left it;
//! - `steps.log`: each step, with the frame the editor had drawn after it;
//! - `deco.log` and `xvfb.log`: the two programs' output;
//! - `result.txt`: `passed`, or the failures, one a line.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};

use super::image::{self, Area};
use super::scenario::{self, Step, Wheel};

/// The X display number. Anything works: the container has no other display.
const DISPLAY: &str = ":7";
/// The socket Xvfb listens on for [`DISPLAY`].
const SOCKET: &str = "/tmp/.X11-unix/X7";
/// The virtual screen. Larger than the window the editor opens, so the
/// window is not clipped.
const SCREEN: &str = "1280x800x24";
/// How long the editor may take to draw its first frame. Software rendering
/// compiles its shaders on first use, which takes seconds on a CI runner.
const FIRST_FRAME: Duration = Duration::from_secs(60);
/// How long drawing must stop before input counts as handled.
const SETTLED: Duration = Duration::from_millis(300);
/// How long to wait for drawing to stop before going on regardless. The
/// editor redraws on a timer while something is in progress, such as a
/// blinking caret, so it may never stop entirely.
const SETTLE_LIMIT: Duration = Duration::from_secs(3);
/// How long `quit` waits for the editor to exit.
const QUIT_LIMIT: Duration = Duration::from_secs(10);
/// How often the report file and the processes are polled.
const POLL: Duration = Duration::from_millis(50);
/// How many lines of `deco.log` a failed run repeats on stderr.
const LOG_TAIL: usize = 40;

/// What the editor's report file says: see `deco_gui::report`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Report {
    /// Frames drawn so far.
    pub frame: u64,
    /// A cell's width and height in pixels.
    pub cell: (f32, f32),
    /// Columns and rows.
    pub grid: (u16, u16),
}

/// Reads a report line such as `frame=3 cell=8.4x19 grid=120x36`.
pub fn parse_report(line: &str) -> Option<Report> {
    let mut frame = None;
    let mut cell = None;
    let mut grid = None;
    for field in line.split_whitespace() {
        let (key, value) = field.split_once('=')?;
        match key {
            "frame" => frame = value.parse().ok(),
            "cell" => {
                let (w, h) = value.split_once('x')?;
                cell = Some((w.parse().ok()?, h.parse().ok()?));
            }
            "grid" => {
                let (c, r) = value.split_once('x')?;
                grid = Some((c.parse().ok()?, r.parse().ok()?));
            }
            _ => {}
        }
    }
    Some(Report {
        frame: frame?,
        cell: cell?,
        grid: grid?,
    })
}

/// The pixel at the centre of cell `col`, `row`, relative to the window.
pub fn cell_centre(report: &Report, (col, row): (u16, u16)) -> Result<(i32, i32)> {
    let (cols, rows) = report.grid;
    ensure!(
        col < cols && row < rows,
        "cell {col},{row} is outside the {cols} by {rows} grid"
    );
    let (width, height) = report.cell;
    Ok((
        ((f32::from(col) + 0.5) * width) as i32,
        ((f32::from(row) + 0.5) * height) as i32,
    ))
}

/// Runs the scenario in `scenario` against the editor binary `deco`, writing
/// to `out`.
pub fn run(scenario: &Path, out: &Path, deco: &Path) -> Result<()> {
    let text = std::fs::read_to_string(scenario.join("scenario"))
        .with_context(|| format!("reading {}", scenario.join("scenario").display()))?;
    let steps = scenario::parse(&text)?;
    let workspace = out.join("workspace");
    std::fs::create_dir_all(&workspace)?;
    let source = scenario.join("workspace");
    if source.is_dir() {
        copy_tree(&source, &workspace)?;
    }

    let scratch = std::env::temp_dir().join("gui-check");
    let dirs = Scratch::create(&scratch)?;
    let mut log = File::create(out.join("steps.log"))?;
    let mut failures = Vec::new();

    let mut xvfb = Command::new("Xvfb")
        .args([
            DISPLAY,
            "-screen",
            "0",
            SCREEN,
            "-nolisten",
            "tcp",
            "-noreset",
        ])
        .arg("-fbdir")
        .arg(&dirs.framebuffer)
        .stdout(Stdio::null())
        .stderr(File::create(out.join("xvfb.log"))?)
        .spawn()
        .context("could not start Xvfb")?;
    let outcome = run_with_display(&steps, out, deco, &workspace, &dirs, &mut log);
    let _ = xvfb.kill();
    let _ = xvfb.wait();

    match outcome {
        Ok(found) => failures.extend(found),
        Err(error) => failures.push(format!("{error:#}")),
    }
    let mut result = File::create(out.join("result.txt"))?;
    if failures.is_empty() {
        writeln!(result, "passed")?;
        Ok(())
    } else {
        for failure in &failures {
            writeln!(result, "{failure}")?;
        }
        // The output directory is an artifact, but a CI log is read first,
        // so the end of the editor's own output is repeated there.
        print_tail(&out.join("deco.log"), LOG_TAIL);
        bail!("{}", failures.join("; "))
    }
}

/// The directories under the container's `/tmp` the two programs use.
struct Scratch {
    framebuffer: PathBuf,
    home: PathBuf,
    runtime: PathBuf,
    report: PathBuf,
}

impl Scratch {
    fn create(root: &Path) -> Result<Self> {
        let dirs = Self {
            framebuffer: root.join("fb"),
            home: root.join("home"),
            runtime: root.join("runtime"),
            report: root.join("report"),
        };
        for dir in [&dirs.framebuffer, &dirs.home, &dirs.runtime] {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        // XDG_RUNTIME_DIR must be private to its user. This runs inside the
        // Linux container; the cfg lets the host build xtask elsewhere.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dirs.runtime, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(dirs)
    }
}

/// The steps, once the display is up. Returns the failures found; an error
/// is a failure that stopped the run.
fn run_with_display(
    steps: &[Step],
    out: &Path,
    deco: &Path,
    workspace: &Path,
    dirs: &Scratch,
    log: &mut File,
) -> Result<Vec<String>> {
    wait_for(Duration::from_secs(10), "Xvfb's socket", || {
        Ok(Path::new(SOCKET).exists())
    })?;

    let Some(Step::Open(args)) = steps.first() else {
        bail!("the scenario does not start with `open`");
    };
    let editor_log = File::create(out.join("deco.log"))?;
    let mut editor = Command::new(deco)
        .arg("--frontend")
        .arg("gui")
        .args(args)
        .current_dir(workspace)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("DISPLAY", DISPLAY)
        .env("HOME", &dirs.home)
        .env("XDG_CONFIG_HOME", dirs.home.join(".config"))
        .env("XDG_DATA_HOME", dirs.home.join(".local/share"))
        .env("XDG_CACHE_HOME", dirs.home.join(".cache"))
        .env("XDG_RUNTIME_DIR", &dirs.runtime)
        .env("DECO_GUI_REPORT", &dirs.report)
        .envs(super::passed_through())
        .stdin(Stdio::null())
        .stdout(editor_log.try_clone()?)
        .stderr(editor_log)
        .spawn()
        .with_context(|| format!("could not start {}", deco.display()))?;
    writeln!(log, "open {}", args.join(" "))?;

    let outcome = run_steps(&steps[1..], out, dirs, &mut editor, log);
    let quit_cleanly = matches!(outcome, Ok(true));
    if editor.try_wait()?.is_none() {
        let _ = editor.kill();
    }
    let status = editor.wait()?;
    writeln!(log, "editor exited: {status}")?;

    let mut failures = match outcome {
        Ok(_) => Vec::new(),
        Err(error) => vec![format!("{error:#}")],
    };
    if quit_cleanly && !status.success() {
        failures.push(format!("the editor exited with {status} after `quit`"));
    }
    for step in steps {
        if let Step::Expect(path, text) = step {
            let file = workspace.join(path);
            match std::fs::read_to_string(&file) {
                Ok(content) if content.contains(text.as_str()) => {}
                Ok(content) => {
                    // Enough to see what is there instead; the whole file is
                    // in the output's workspace.
                    let start: String = content.chars().take(200).collect();
                    failures.push(format!(
                        "{path} does not contain {text:?}; it starts {start:?}"
                    ));
                }
                Err(error) => failures.push(format!("{path}: {error}")),
            }
        }
    }
    Ok(failures)
}

/// Runs the steps after `open`. Returns whether a `quit` step ended the
/// editor.
fn run_steps(
    steps: &[Step],
    out: &Path,
    dirs: &Scratch,
    editor: &mut Child,
    log: &mut File,
) -> Result<bool> {
    let started = Instant::now();
    wait_for(FIRST_FRAME, "the editor's first frame", || {
        if let Some(status) = editor.try_wait()? {
            bail!("the editor exited with {status} before drawing; see deco.log");
        }
        Ok(read_report(&dirs.report).is_some())
    })?;
    let window = find_window()?;
    // Without a window manager, keyboard focus follows the pointer unless it
    // is set; set it, and put the pointer over the window as well.
    xdotool(&["windowfocus", "--sync", &window.id])?;
    xdotool(&[
        "mousemove",
        "--sync",
        &(window.area.x + window.area.width / 2).to_string(),
        &(window.area.y + window.area.height / 2).to_string(),
    ])?;
    let mut report = settle(&dirs.report)?;
    writeln!(
        log,
        "first frame after {} ms: {} by {} cells of {}x{} px, window {}x{} at {},{}",
        started.elapsed().as_millis(),
        report.grid.0,
        report.grid.1,
        report.cell.0,
        report.cell.1,
        window.area.width,
        window.area.height,
        window.area.x,
        window.area.y
    )?;

    let mut shots = 0;
    for step in steps {
        if let Some(status) = editor.try_wait()? {
            bail!("the editor exited with {status} before {step:?}; see deco.log");
        }
        let at = |cell| -> Result<(String, String)> {
            let (x, y) = cell_centre(&report, cell)?;
            Ok((
                (window.area.x as i32 + x).to_string(),
                (window.area.y as i32 + y).to_string(),
            ))
        };
        match step {
            Step::Open(_) => bail!("`open` after the start"),
            Step::Shot(name) => {
                shots += 1;
                let file = out.join(format!("{shots:02}-{name}.png"));
                shoot(&dirs.framebuffer, window.area, &file)?;
                writeln!(log, "shot {}", file.display())?;
                continue;
            }
            Step::Click(col, row) => {
                let (x, y) = at((*col, *row))?;
                xdotool(&["mousemove", "--sync", &x, &y, "click", "1"])?;
            }
            Step::DoubleClick(col, row) => {
                let (x, y) = at((*col, *row))?;
                xdotool(&[
                    "mousemove",
                    "--sync",
                    &x,
                    &y,
                    "click",
                    "--repeat",
                    "2",
                    "--delay",
                    "80",
                    "1",
                ])?;
            }
            Step::Drag(from, to) => {
                let (x1, y1) = at(*from)?;
                let (x2, y2) = at(*to)?;
                let mid_x = ((x1.parse::<i32>()? + x2.parse::<i32>()?) / 2).to_string();
                let mid_y = ((y1.parse::<i32>()? + y2.parse::<i32>()?) / 2).to_string();
                xdotool(&[
                    "mousemove",
                    "--sync",
                    &x1,
                    &y1,
                    "mousedown",
                    "1",
                    "mousemove",
                    "--sync",
                    &mid_x,
                    &mid_y,
                    "mousemove",
                    "--sync",
                    &x2,
                    &y2,
                    "mouseup",
                    "1",
                ])?;
            }
            Step::Scroll(wheel, cell, count) => {
                let (x, y) = at(*cell)?;
                let button = match wheel {
                    Wheel::Up => "4",
                    Wheel::Down => "5",
                };
                xdotool(&[
                    "mousemove",
                    "--sync",
                    &x,
                    &y,
                    "click",
                    "--repeat",
                    &count.to_string(),
                    "--delay",
                    "30",
                    button,
                ])?;
            }
            Step::Key(chord) => xdotool(&["key", chord])?,
            Step::Type(text) => xdotool(&["type", "--delay", "20", "--", text])?,
            Step::Wait(ms) => std::thread::sleep(Duration::from_millis(*ms)),
            Step::Expect(..) => {
                // Checked once the editor has exited and saved what it will.
                continue;
            }
            Step::Quit(chord) => {
                xdotool(&["key", chord])?;
                writeln!(log, "{step:?}")?;
                wait_for(QUIT_LIMIT, "the editor to exit", || {
                    Ok(editor.try_wait()?.is_some())
                })?;
                return Ok(true);
            }
        }
        if step.sends_input() {
            report = settle(&dirs.report)?;
        }
        writeln!(log, "{step:?} -> frame {}", report.frame)?;
    }
    Ok(false)
}

/// The editor's window: its X id and where it is on the screen.
struct Window {
    id: String,
    area: Area,
}

fn find_window() -> Result<Window> {
    let mut id = String::new();
    wait_for(Duration::from_secs(10), "the editor's window", || {
        let output = Command::new("xdotool")
            .args(["search", "--onlyvisible", "--name", "deco"])
            .env("DISPLAY", DISPLAY)
            .output()?;
        id = String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
        Ok(!id.is_empty())
    })?;
    let output = Command::new("xdotool")
        .args(["getwindowgeometry", "--shell", &id])
        .env("DISPLAY", DISPLAY)
        .output()?;
    ensure!(
        output.status.success(),
        "xdotool could not read the window's geometry"
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let value = |key: &str| -> Result<u32> {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .with_context(|| format!("xdotool did not report {key}"))?
            .parse::<i64>()
            .map(|v| v.max(0) as u32)
            .with_context(|| format!("xdotool reported a {key} that is not a number"))
    };
    Ok(Window {
        area: Area {
            x: value("X")?,
            y: value("Y")?,
            width: value("WIDTH")?,
            height: value("HEIGHT")?,
        },
        id,
    })
}

fn xdotool(args: &[&str]) -> Result<()> {
    let status = Command::new("xdotool")
        .args(args)
        .env("DISPLAY", DISPLAY)
        .status()
        .context("could not run xdotool")?;
    ensure!(
        status.success(),
        "`xdotool {}` failed with {status}",
        args.join(" ")
    );
    Ok(())
}

fn read_report(path: &Path) -> Option<Report> {
    parse_report(&std::fs::read_to_string(path).ok()?)
}

/// Waits until the editor has drawn nothing new for [`SETTLED`], or for
/// [`SETTLE_LIMIT`] at most, and returns the last report.
fn settle(path: &Path) -> Result<Report> {
    let started = Instant::now();
    let mut last = read_report(path).context("the editor's report file is missing")?;
    let mut since = Instant::now();
    // The input may reach the editor a moment after xdotool returns.
    std::thread::sleep(POLL * 2);
    while started.elapsed() < SETTLE_LIMIT {
        std::thread::sleep(POLL);
        let now = read_report(path).unwrap_or(last);
        if now.frame != last.frame {
            last = now;
            since = Instant::now();
        } else if since.elapsed() >= SETTLED {
            break;
        }
    }
    Ok(last)
}

fn shoot(framebuffer: &Path, area: Area, file: &Path) -> Result<()> {
    let bytes =
        std::fs::read(framebuffer.join("Xvfb_screen0")).context("reading Xvfb's framebuffer")?;
    let picture = image::read_xwd(&bytes, Some(area))?;
    std::fs::write(file, image::png(&picture)?)
        .with_context(|| format!("writing {}", file.display()))
}

/// Prints the last `lines` lines of `path` to stderr, or nothing when it
/// cannot be read.
fn print_tail(path: &Path, lines: usize) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    eprintln!(
        "--- last {} lines of {} ---",
        all.len() - start,
        path.display()
    );
    for line in &all[start..] {
        eprintln!("{line}");
    }
}

fn wait_for(limit: Duration, what: &str, mut done: impl FnMut() -> Result<bool>) -> Result<()> {
    let started = Instant::now();
    loop {
        if done()? {
            return Ok(());
        }
        if started.elapsed() >= limit {
            bail!("gave up waiting for {what} after {} s", limit.as_secs());
        }
        std::thread::sleep(POLL);
    }
}

/// Copies the files and directories under `from` into `to`. Symbolic links
/// are not followed or copied: a scenario's workspace is plain files.
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    for entry in std::fs::read_dir(from).with_context(|| format!("reading {}", from.display()))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target)
                .with_context(|| format!("copying {}", entry.path().display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_line_is_read_and_a_partial_one_is_not() {
        assert_eq!(
            parse_report("frame=12 cell=8.4x19 grid=121x36\n"),
            Some(Report {
                frame: 12,
                cell: (8.4, 19.0),
                grid: (121, 36),
            })
        );
        assert_eq!(parse_report("frame=12 cell=8.4x19"), None);
        assert_eq!(parse_report("frame=x cell=8.4x19 grid=1x1"), None);
    }

    #[test]
    fn a_cell_is_clicked_at_its_centre_and_only_inside_the_grid() {
        let report = Report {
            frame: 1,
            cell: (10.0, 20.0),
            grid: (5, 3),
        };
        assert_eq!(cell_centre(&report, (0, 0)).unwrap(), (5, 10));
        assert_eq!(cell_centre(&report, (4, 2)).unwrap(), (45, 50));
        assert!(cell_centre(&report, (5, 0)).is_err());
        assert!(cell_centre(&report, (0, 3)).is_err());
    }

    #[test]
    fn the_workspace_is_copied_with_its_directories() {
        let root = std::env::temp_dir().join(format!("xtask-copy-tree-{}", std::process::id()));
        let from = root.join("from");
        let to = root.join("to");
        std::fs::create_dir_all(from.join("sub")).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(from.join("a.txt"), "a").unwrap();
        std::fs::write(from.join("sub/b.txt"), "b").unwrap();
        copy_tree(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("a.txt")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(to.join("sub/b.txt")).unwrap(), "b");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
