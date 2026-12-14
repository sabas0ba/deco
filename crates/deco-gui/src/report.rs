//! A file that states what the window last drew, for a program driving the
//! window from outside.
//!
//! `cargo xtask gui-check` runs the frontend on a virtual display and sends it
//! pointer and key events. To click a cell it needs the cell's size in
//! pixels, which depends on the font the container has. To take a screenshot
//! after an input has been handled, it needs to know when drawing stopped.
//! When `DECO_GUI_REPORT` names a file, the frontend rewrites that file after
//! every frame it draws:
//!
//! ```text
//! frame=12 cell=8.4x19 grid=121x36
//! ```
//!
//! `frame` counts the frames drawn, `cell` is the width and height of a cell
//! in physical pixels, and `grid` is the number of columns and rows. The file
//! is written to a temporary name and renamed over the old one, so a reader
//! never sees a partial line. Nothing is written when the variable is unset.

use std::path::PathBuf;

use crate::grid::Metrics;

/// The variable that names the report file.
pub const VARIABLE: &str = "DECO_GUI_REPORT";

/// Where the report goes, and how many frames have been drawn.
#[derive(Debug)]
pub struct Report {
    path: PathBuf,
    frames: u64,
}

impl Report {
    /// The report named by the environment, if any.
    pub fn from_env() -> Option<Self> {
        let path = std::env::var_os(VARIABLE).filter(|value| !value.is_empty())?;
        Some(Self {
            path: PathBuf::from(path),
            frames: 0,
        })
    }

    /// Records that a frame of `grid` cells was drawn with `metrics`.
    ///
    /// A failure to write is ignored: the report is for a test harness, and
    /// the editor must keep working without it.
    pub fn frame_drawn(&mut self, metrics: Metrics, grid: (u16, u16)) {
        self.frames += 1;
        let line = line(self.frames, metrics, grid);
        let staging = self.path.with_extension("tmp");
        if std::fs::write(&staging, line).is_ok() {
            let _ = std::fs::rename(&staging, &self.path);
        }
    }
}

/// The report's line for frame `frame`.
pub fn line(frame: u64, metrics: Metrics, (cols, rows): (u16, u16)) -> String {
    format!(
        "frame={frame} cell={}x{} grid={cols}x{rows}\n",
        metrics.cell_width, metrics.line_height
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_states_the_frame_the_cell_and_the_grid() {
        let metrics = Metrics {
            font_size: 14.0,
            line_height: 19.0,
            cell_width: 8.4,
        };
        assert_eq!(
            line(3, metrics, (120, 36)),
            "frame=3 cell=8.4x19 grid=120x36\n"
        );
    }

    #[test]
    fn each_frame_replaces_the_file() {
        let dir = std::env::temp_dir().join(format!("deco-gui-report-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("report");
        let mut report = Report {
            path: path.clone(),
            frames: 0,
        };
        let metrics = Metrics {
            font_size: 10.0,
            line_height: 12.0,
            cell_width: 6.0,
        };
        report.frame_drawn(metrics, (10, 5));
        report.frame_drawn(metrics, (11, 5));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "frame=2 cell=6x12 grid=11x5\n"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
