//! The steps of a GUI check, read from a scenario file.
//!
//! A scenario is a directory holding a `scenario` file and an optional
//! `workspace` directory. The editor starts in a copy of the workspace, so the
//! files it saves are part of the output. The file has one step a line; `#`
//! starts a comment line, and blank lines are skipped.
//!
//! ```text
//! # What the scenario shows.
//! open notes.txt            # the editor's arguments; the first step
//! shot opened               # a screenshot, written as NN-opened.png
//! click 4 2                 # a click on column 4, row 2 of the grid
//! double-click 4 2
//! drag 0 1 10 3             # press at 0,1, move to 10,3, release
//! scroll down 10 5 3        # three wheel steps over column 10, row 5
//! key ctrl+shift+p          # a chord in xdotool's key syntax
//! type some text            # the rest of the line, typed
//! wait 500                  # milliseconds, when settling is not enough
//! expect notes.txt one\ntwo # the file in the workspace contains this text
//! quit ctrl+q               # sends the chord and waits for the editor to exit
//! ```
//!
//! Cells are counted from 0 at the top left of the window, as the renderer
//! counts them. After each step that sends input, the driver waits until the
//! editor stops drawing new frames before it runs the next step.

use anyhow::{bail, ensure, Context, Result};

/// A mouse wheel direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wheel {
    /// Away from the user.
    Up,
    /// Towards the user.
    Down,
}

/// One step of a scenario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Start the editor with these arguments.
    Open(Vec<String>),
    /// Write a screenshot with this name.
    Shot(String),
    /// Click once on a cell.
    Click(u16, u16),
    /// Click twice on a cell.
    DoubleClick(u16, u16),
    /// Press on one cell, move to another, release.
    Drag((u16, u16), (u16, u16)),
    /// Turn the wheel over a cell.
    Scroll(Wheel, (u16, u16), u16),
    /// Press a chord.
    Key(String),
    /// Type text.
    Type(String),
    /// Wait a number of milliseconds.
    Wait(u64),
    /// The workspace file contains the text once the editor has exited.
    Expect(String, String),
    /// Press a chord and wait for the editor to exit.
    Quit(String),
}

impl Step {
    /// Whether the step sends input to the editor, after which the driver
    /// waits for drawing to settle.
    pub fn sends_input(&self) -> bool {
        matches!(
            self,
            Step::Click(..)
                | Step::DoubleClick(..)
                | Step::Drag(..)
                | Step::Scroll(..)
                | Step::Key(_)
                | Step::Type(_)
        )
    }
}

/// Reads a scenario file. The first step must be `open`, and it is the only
/// `open`.
pub fn parse(text: &str) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let step = parse_line(line).with_context(|| format!("line {number}: `{line}`"))?;
        if matches!(step, Step::Open(_)) != steps.is_empty() {
            bail!("line {number}: `open` must be the first step, and only the first");
        }
        steps.push(step);
    }
    ensure!(!steps.is_empty(), "the scenario has no steps");
    Ok(steps)
}

fn parse_line(line: &str) -> Result<Step> {
    let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim();
    let args: Vec<&str> = rest.split_whitespace().collect();
    let cell = |at: usize| -> Result<(u16, u16)> {
        let col = args.get(at).context("a column is missing")?;
        let row = args.get(at + 1).context("a row is missing")?;
        Ok((
            col.parse()
                .with_context(|| format!("`{col}` is not a column"))?,
            row.parse()
                .with_context(|| format!("`{row}` is not a row"))?,
        ))
    };
    let exactly = |count: usize| -> Result<()> {
        ensure!(
            args.len() == count,
            "`{word}` takes {count} arguments, not {}",
            args.len()
        );
        Ok(())
    };
    Ok(match word {
        "open" => Step::Open(args.iter().map(|arg| arg.to_string()).collect()),
        "shot" => {
            exactly(1)?;
            let name = args[0];
            ensure!(
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
                "a shot's name is letters, digits, `-` and `_`"
            );
            Step::Shot(name.to_string())
        }
        "click" => {
            exactly(2)?;
            let (col, row) = cell(0)?;
            Step::Click(col, row)
        }
        "double-click" => {
            exactly(2)?;
            let (col, row) = cell(0)?;
            Step::DoubleClick(col, row)
        }
        "drag" => {
            exactly(4)?;
            Step::Drag(cell(0)?, cell(2)?)
        }
        "scroll" => {
            ensure!(
                args.len() == 3 || args.len() == 4,
                "`scroll` takes a direction, a cell and an optional count"
            );
            let wheel = match args[0] {
                "up" => Wheel::Up,
                "down" => Wheel::Down,
                other => bail!("`{other}` is not `up` or `down`"),
            };
            let count = match args.get(3) {
                Some(count) => count
                    .parse()
                    .with_context(|| format!("`{count}` is not a count"))?,
                None => 1,
            };
            Step::Scroll(wheel, cell(1)?, count)
        }
        "key" => {
            exactly(1)?;
            Step::Key(args[0].to_string())
        }
        "type" => {
            ensure!(!rest.is_empty(), "`type` needs text");
            Step::Type(unescape(rest)?)
        }
        "wait" => {
            exactly(1)?;
            Step::Wait(
                args[0]
                    .parse()
                    .with_context(|| format!("`{}` is not a number of milliseconds", args[0]))?,
            )
        }
        "expect" => {
            let (path, text) = rest
                .split_once(' ')
                .context("`expect` needs a file and text")?;
            ensure!(
                !path.starts_with('/') && !path.split('/').any(|part| part == ".."),
                "the file is a path inside the workspace"
            );
            Step::Expect(path.to_string(), unescape(text.trim_start())?)
        }
        "quit" => {
            exactly(1)?;
            Step::Quit(args[0].to_string())
        }
        other => bail!("`{other}` is not a step"),
    })
}

/// `\n`, `\t` and `\\` as the characters they name.
fn unescape(text: &str) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(other) => bail!("`\\{other}` is not an escape; use `\\n`, `\\t` or `\\\\`"),
            None => bail!("a `\\` ends the line"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step_is_read() {
        let steps = parse(
            "# a comment\n\
             open notes.txt --flag\n\
             \n\
             shot opened\n\
             click 4 2\n\
             double-click 5 3\n\
             drag 0 1 10 3\n\
             scroll down 10 5 3\n\
             scroll up 1 1\n\
             key ctrl+shift+p\n\
             type  two words\\n\n\
             wait 250\n\
             expect notes.txt one\\ttwo\n\
             quit ctrl+q\n",
        )
        .unwrap();
        assert_eq!(
            steps,
            [
                Step::Open(vec!["notes.txt".into(), "--flag".into()]),
                Step::Shot("opened".into()),
                Step::Click(4, 2),
                Step::DoubleClick(5, 3),
                Step::Drag((0, 1), (10, 3)),
                Step::Scroll(Wheel::Down, (10, 5), 3),
                Step::Scroll(Wheel::Up, (1, 1), 1),
                Step::Key("ctrl+shift+p".into()),
                Step::Type("two words\n".into()),
                Step::Wait(250),
                Step::Expect("notes.txt".into(), "one\ttwo".into()),
                Step::Quit("ctrl+q".into()),
            ]
        );
    }

    #[test]
    fn open_comes_first_and_once() {
        assert!(parse("shot a\nopen\n").is_err());
        assert!(parse("open\nopen\n").is_err());
        assert!(parse("# nothing\n").is_err());
        assert!(parse("open\n").is_ok());
    }

    #[test]
    fn a_mistake_names_its_line() {
        let error = parse("open\nclick 4\n").unwrap_err();
        assert!(format!("{error:#}").contains("line 2"), "{error:#}");
        assert!(parse("open\nclick a 1\n").is_err());
        assert!(parse("open\nscroll sideways 1 1\n").is_err());
        assert!(parse("open\nfly 1\n").is_err());
        assert!(parse("open\ntype a\\q\n").is_err());
    }

    #[test]
    fn shot_names_and_expected_files_stay_inside_the_output() {
        assert!(parse("open\nshot ../x\n").is_err());
        assert!(parse("open\nexpect ../x a\n").is_err());
        assert!(parse("open\nexpect /etc/passwd a\n").is_err());
    }

    #[test]
    fn only_input_waits_for_drawing_to_settle() {
        assert!(Step::Key("a".into()).sends_input());
        assert!(!Step::Shot("a".into()).sends_input());
        assert!(!Step::Quit("ctrl+q".into()).sends_input());
    }
}
