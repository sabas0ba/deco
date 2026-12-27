//! An open document and the view onto it.

use std::path::{Path, PathBuf};

use deco_config::EditorSettings;
use deco_core::{Buffer, History, LineEnding, Position, SelectionSet, Transaction};
use deco_syntax::Syntax;

/// Guesses a language id from a path, using the associations deco knows about
/// before any extension has contributed its own.
pub fn language_for_path(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    let by_name = match name {
        "Cargo.toml" | "Cargo.lock" => Some("toml"),
        "flake.lock" => Some("json"),
        "Makefile" | "makefile" | "GNUmakefile" | "Justfile" | "justfile" => Some("makefile"),
        "Dockerfile" => Some("dockerfile"),
        _ => None,
    };
    if by_name.is_some() {
        return by_name;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "py" => "python",
        "go" => "go",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" => "cpp",
        "cs" => "csharp",
        "java" => "java",
        "scala" | "sc" => "scala",
        "zig" => "zig",
        "nix" => "nix",
        "rb" => "ruby",
        "sh" | "bash" | "zsh" => "shellscript",
        "json" => "json",
        "jsonc" => "jsonc",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" => "markdown",
        "html" | "htm" => "html",
        "css" => "css",
        "sql" => "sql",
        "lua" => "lua",
        "xml" => "xml",
        _ => return None,
    })
}

/// The most edits recorded for one `textDocument/didChange`. Beyond this
/// the whole text is sent instead.
const MAX_SYNC_CHANGES: usize = 1024;

/// Every language deco knows an identifier for, and what to call it.
///
/// # Why this is a list and not derived from [`language_for_path`]
///
/// Detection maps *file names* to identifiers. Several file patterns can map to
/// one identifier, and some identifiers have no pattern: no extension maps to
/// `plaintext`. This list is the reverse mapping: the identifiers a user can
/// choose and the title shown for each.
///
/// The picker shows both the identifier and the title, because the title does
/// not show the identifier. The identifier is what `[rust]` in a
/// `settings.json` refers to, what a language server is matched on, and what
/// selects the lexer.
///
/// Entries are in the picker's order (by title, ignoring case), so the source
/// matches the list a user sees.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("c", "C"),
    ("csharp", "C#"),
    ("cpp", "C++"),
    ("css", "CSS"),
    ("dockerfile", "Dockerfile"),
    ("go", "Go"),
    ("html", "HTML"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("javascriptreact", "JavaScript React"),
    ("json", "JSON"),
    ("jsonc", "JSON with Comments"),
    ("lua", "Lua"),
    ("makefile", "Makefile"),
    ("markdown", "Markdown"),
    ("nix", "Nix"),
    ("plaintext", "Plain Text"),
    ("python", "Python"),
    ("ruby", "Ruby"),
    ("rust", "Rust"),
    ("scala", "Scala"),
    ("shellscript", "Shell Script"),
    ("sql", "SQL"),
    ("toml", "TOML"),
    ("typescript", "TypeScript"),
    ("typescriptreact", "TypeScript React"),
    ("xml", "XML"),
    ("yaml", "YAML"),
    ("zig", "Zig"),
];

/// What to call `language`, or the identifier itself if deco has no name for it.
///
/// An unknown identifier can come from a `settings.json` or a server. It is
/// shown verbatim rather than hidden.
pub fn language_title(language: &str) -> &str {
    LANGUAGES
        .iter()
        .find(|(id, _)| *id == language)
        .map(|(_, title)| *title)
        .unwrap_or(language)
}

/// The token that starts a line comment in `language`, if it has one.
pub fn line_comment_token(language: Option<&str>) -> Option<&'static str> {
    Some(match language? {
        "rust" | "typescript" | "typescriptreact" | "javascript" | "javascriptreact" | "go"
        | "c" | "cpp" | "csharp" | "java" | "scala" | "zig" | "css" | "jsonc" => "//",
        "python" | "shellscript" | "yaml" | "toml" | "ruby" | "makefile" | "dockerfile" | "nix" => {
            "#"
        }
        "lua" | "sql" => "--",
        _ => return None,
    })
}

/// The tokens that open and close a block comment in `language`.
///
/// # What is deliberately absent
///
/// - **Shell, YAML, TOML, Makefile, Dockerfile.** They have no block comment,
///   and VS Code does not define one for them either.
/// - **Ruby**, whose `=begin` / `=end` must each be alone at the start of a
///   line. VS Code offers them anyway. Wrapping a selection in the middle of a
///   line with them produces text Ruby cannot parse, so deco reports that the
///   language has no block comment instead of producing invalid code.
/// - **JSON**, which has no comments at all. `jsonc` does.
///
/// **Python's `"""` is a string, not a comment.** VS Code inserts it, and Python
/// programmers use it to comment out a block. It disables the code as an
/// expression statement, so it is valid only where a statement is allowed. deco
/// follows VS Code here.
///
/// HTML, XML and Markdown are included even though [`deco_syntax`] has no lexer
/// for them, because wrapping a selection needs only the delimiters, not
/// a grammar.
pub fn block_comment_tokens(language: Option<&str>) -> Option<(&'static str, &'static str)> {
    Some(match language? {
        "rust" | "typescript" | "typescriptreact" | "javascript" | "javascriptreact" | "go"
        | "c" | "cpp" | "csharp" | "java" | "scala" | "nix" | "css" | "jsonc" | "sql" => {
            ("/*", "*/")
        }
        "html" | "xml" | "markdown" => ("<!--", "-->"),
        "lua" => ("--[[", "]]"),
        "python" => ("\"\"\"", "\"\"\""),
        _ => return None,
    })
}

/// The bracket and quote pairs `editor.autoClosingBrackets` closes in `language`.
///
/// # Why a table and not one list
///
/// The pairs depend on the language, which is what VS Code's `languageDefined`
/// means. Two cases require the table:
///
/// - **Rust's `'` is a lifetime**, not a quote. `&'a str` is common, and closing
///   the quote would produce `&''a str`. rust-analyzer's language configuration
///   omits it for the same reason.
/// - **Markdown, HTML and XML have no `'` pair** either. An apostrophe in prose
///   is much more common there than a quoted string, and closing it would
///   produce `don''t`.
///
/// A language without an entry gets the brackets and the double quote, which
/// are the pairs every language in the table shares.
pub fn bracket_pairs(language: Option<&str>) -> &'static [(char, char)] {
    const BRACKETS: &[(char, char)] = &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"')];
    const WITH_APOSTROPHE: &[(char, char)] =
        &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')];
    const BACKTICK: &[(char, char)] = &[
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('"', '"'),
        ('\'', '\''),
        ('`', '`'),
    ];
    match language {
        // A backtick starts a template literal in these languages.
        Some("typescript" | "typescriptreact" | "javascript" | "javascriptreact") => BACKTICK,
        // Here `'` is a lifetime, a Nix prime identifier, an apostrophe, or a tag delimiter.
        Some("rust" | "nix" | "markdown" | "html" | "xml") => BRACKETS,
        Some(_) | None => WITH_APOSTROPHE,
    }
}

/// An open document.
#[derive(Debug)]
pub struct Document {
    /// Navigation state belongs to the document, so another tab cannot reuse it.
    pub(crate) snippet: Option<crate::snippet::ActiveSnippet>,
    /// The text.
    pub buffer: Buffer,
    /// The edits since a language server was last told about the text, in
    /// the order `textDocument/didChange` sends them, or `None` once an edit
    /// went unrecorded and only the whole text describes the change.
    ///
    /// See [`Document::take_sync_changes`].
    sync_changes: Option<Vec<deco_lsp::sync::ContentChange>>,
    /// Undo/redo for this document.
    pub history: History,
    /// Where it came from, if it was loaded from disk.
    pub path: Option<PathBuf>,
    /// The detected language id.
    pub language_id: Option<String>,
    /// Whether the language was chosen by hand rather than from the file name.
    ///
    /// Stored explicitly rather than derived by comparing the language with the
    /// one the extension implies. Choosing Rust for a `.rs` file, for example to
    /// keep it before a rename, would otherwise be indistinguishable from making
    /// no choice, and the choice would be lost when the file is renamed to an
    /// extension that maps to a different language.
    pub language_pinned: bool,
    /// Settings resolved for this document's language.
    pub settings: EditorSettings,
    /// Whether the buffer differs from what is on disk.
    pub dirty: bool,
    /// Whether this is a preview, as `workbench.editor.enablePreview` makes a
    /// file opened from the tree: the next file opened the same way replaces
    /// it rather than opening beside it. Editing it, or
    /// `workbench.action.keepEditor`, keeps it.
    pub preview: bool,
    /// The encoding the file was read in and is written back in.
    ///
    /// `files.encoding` for a new document; the frontend sets it from what it
    /// read, which a byte order mark can override; see `deco_encoding::decode`.
    pub encoding: deco_encoding::Encoding,
    /// Highlighting for this document's language.
    ///
    /// Stored here rather than in a frontend because the lexer state at the
    /// start of each line depends on the text, not on the screen, and because
    /// both frontends would otherwise keep their own copy.
    pub syntax: Syntax,
    /// The indentation detected from the file's text, if any.
    ///
    /// Detected once, when the file is opened, and re-applied by
    /// [`Document::apply_overrides`] every time the settings are resolved again.
    /// It is a separate field rather than merged into [`Document::settings`] for
    /// two reasons: a language change re-resolves the settings from scratch and
    /// would discard it, and detecting it again would require copying the whole
    /// file.
    pub indentation: deco_config::indent::Guess,
    /// The word-wrap mode set by `alt+z` for this document, or `None` to follow
    /// `editor.wordWrap`.
    ///
    /// Stored separately for the same reason: re-resolving the settings must not
    /// discard a choice made from the keyboard.
    pub wrap_override: Option<deco_config::WordWrap>,
    /// Lines whose leading whitespace was inserted by an auto-indent and not typed.
    ///
    /// `editor.trimAutoWhitespace` removes that whitespace so that an extra
    /// `enter` does not leave a line of trailing spaces in a diff. Each entry is
    /// a line and the number of UTF-16 units of whitespace inserted there.
    ///
    /// The entries are hints only. Before deleting, the line is checked against
    /// the buffer, and only a line that still contains exactly that whitespace
    /// and nothing else is trimmed. A stale entry therefore cannot delete text;
    /// at worst it has no effect.
    pub auto_whitespace: Vec<(u32, u32)>,
    /// Whether the file's indentation differed from the settings and was used.
    ///
    /// This is not the same as "indentation was detected". If a two-space file
    /// is detected as two-space and `editor.tabSize` is already two, nothing was
    /// overridden, and reporting it would leave a permanent note in the status
    /// bar with nothing to report. Set by [`Document::apply_overrides`], the only
    /// place where both values are available.
    pub indentation_overridden: bool,
}

/// The line ending `files.eol` asks for, or `None` when it defers.
///
/// `auto` defers, and it is the only value that does not name an ending.
/// Callers decide when the setting applies. See [`Document::from_file`], where
/// it applies only to a file with no line ending of its own.
fn configured_eol(setting: deco_config::EolSetting) -> Option<LineEnding> {
    match setting {
        deco_config::EolSetting::Lf => Some(LineEnding::Lf),
        deco_config::EolSetting::Crlf => Some(LineEnding::Crlf),
        deco_config::EolSetting::Auto => None,
    }
}

impl Document {
    /// A new, empty, untitled document.
    ///
    /// No indentation is detected for an empty buffer, so the settings apply
    /// until something is typed. VS Code also does not re-detect while typing;
    /// detection applies to existing files.
    pub fn untitled(settings: EditorSettings) -> Self {
        let mut buffer = Buffer::new();
        // There is no text to detect from, so `files.eol` ("the default end of
        // line character") applies directly.
        if let Some(eol) = configured_eol(settings.eol) {
            buffer.set_line_ending(eol);
        }
        let encoding = settings.encoding;
        Self {
            buffer,
            sync_changes: Some(Vec::new()),
            snippet: None,
            history: History::default(),
            path: None,
            language_id: None,
            language_pinned: false,
            settings,
            indentation: deco_config::indent::Guess::default(),
            wrap_override: None,
            indentation_overridden: false,
            auto_whitespace: Vec::new(),
            dirty: false,
            preview: false,
            encoding,
            syntax: Syntax::new(None),
        }
    }

    /// A document backed by `path` with contents `text`.
    pub fn from_file(path: PathBuf, text: &str, settings: EditorSettings) -> Self {
        let language_id = language_for_path(&path).map(str::to_owned);
        let mut buffer = Buffer::from_text(text);
        // A file that already has a line ending keeps it regardless of
        // `files.eol`. VS Code documents the key as the ending for a *new* file,
        // and applying it on open would rewrite every line. The ending changes
        // only when the user changes it explicitly.
        //
        // For a file with no line terminator (empty, or one line without a
        // break), the setting decides.
        if LineEnding::detected(text).is_none() {
            if let Some(eol) = configured_eol(settings.eol) {
                buffer.set_line_ending(eol);
            }
        }
        let encoding = settings.encoding;
        let mut document = Self {
            buffer,
            sync_changes: Some(Vec::new()),
            snippet: None,
            history: History::default(),
            path: Some(path),
            syntax: Syntax::new(language_id.as_deref()),
            language_id,
            language_pinned: false,
            settings,
            indentation: deco_config::indent::guess(text),
            wrap_override: None,
            indentation_overridden: false,
            auto_whitespace: Vec::new(),
            dirty: false,
            preview: false,
            encoding,
        };
        document.apply_overrides();
        document
    }

    /// Re-applies the detected indentation and the keyboard word-wrap override on
    /// top of the settings.
    ///
    /// [`crate::Session`] calls this after every re-resolution (a workspace layer
    /// arriving, a rename, a language change), because each of those replaces
    /// the whole [`EditorSettings`] and would otherwise discard the two values
    /// that did not come from `settings.json`.
    ///
    /// `editor.detectIndentation` is read from the freshly resolved settings, so
    /// turning it off in workspace settings takes effect here rather than needing the
    /// file to be reopened.
    pub fn apply_overrides(&mut self) {
        let configured = (self.settings.insert_spaces, self.settings.tab_size);
        if self.settings.detect_indentation {
            // The two values are independent. A tab-indented file determines
            // `insertSpaces` but not the tab width, so `editor.tabSize` still
            // sets the width, as in VS Code.
            if let Some(spaces) = self.indentation.insert_spaces {
                self.settings.insert_spaces = spaces;
            }
            if let Some(size) = self.indentation.tab_size {
                self.settings.tab_size = size;
            }
        }
        self.indentation_overridden =
            (self.settings.insert_spaces, self.settings.tab_size) != configured;
        if let Some(wrap) = self.wrap_override {
            self.settings.word_wrap = wrap;
        }
    }

    /// Applies `transaction` to the text, returning its inverse.
    ///
    /// This is the only place an edit mutates the buffer, so all state derived
    /// from the text is invalidated here instead of by each caller: the active
    /// snippet's tab stops are updated for an edit confined to the current one,
    /// and snippet navigation ends for any other edit. Highlighting is
    /// invalidated from the first line the edit touches.
    pub fn apply(&mut self, transaction: &Transaction) -> Transaction {
        if self
            .snippet
            .as_mut()
            .is_some_and(|snippet| !snippet.apply(transaction))
        {
            self.snippet = None;
        }
        // Invalidate from the earliest line the edit touched. State above it is
        // still valid, because a change on line 900 cannot affect the lexer
        // state at line 3. This avoids re-lexing a large file on every edit.
        let first = transaction
            .changes()
            .iter()
            .map(|change| change.range.start.line as usize)
            .min()
            .unwrap_or(0);
        self.syntax.invalidate_from(first);
        self.record_sync_changes(transaction);
        self.buffer.apply(transaction)
    }

    /// Records `transaction`, about to be applied, for the next
    /// `textDocument/didChange`.
    ///
    /// A transaction's ranges all refer to the text before it, as the buffer
    /// applies them. A server applies each change to the text the previous one
    /// left, so they are recorded last first: a change never moves the text
    /// before it, so every earlier range still means the same text. Two
    /// insertions at one place are applied in the same order by both, which
    /// leaves them in the transaction's order. Each range is clamped as the
    /// buffer clamps it, so the server replaces exactly what the buffer does.
    fn record_sync_changes(&mut self, transaction: &Transaction) {
        let Some(changes) = self.sync_changes.as_mut() else {
            return;
        };
        if changes.len() + transaction.changes().len() > MAX_SYNC_CHANGES {
            // Past this the whole text is no more to send, and a journal for
            // a document no server reads would otherwise grow without end.
            self.sync_changes = None;
            return;
        }
        for change in transaction.changes().iter().rev() {
            changes.push(deco_lsp::sync::ContentChange::Incremental {
                range: self.buffer.clamp_range(change.range),
                text: change.text.to_string(),
            });
        }
    }

    /// The edits since the last call, for an incremental
    /// `textDocument/didChange`, or `None` when an edit went unrecorded (an
    /// undo, a redo) and the whole text must be sent. Starts recording again
    /// from the current text either way.
    pub fn take_sync_changes(&mut self) -> Option<Vec<deco_lsp::sync::ContentChange>> {
        self.sync_changes.replace(Vec::new())
    }

    /// Marks everything derived from the text as unknown.
    ///
    /// Used for a change that did not go through [`Document::apply`], such as
    /// undo and redo, which apply their own transactions inside the history.
    pub fn invalidate(&mut self) {
        self.snippet = None;
        self.sync_changes = None;
        self.syntax.invalidate_from(0);
    }

    /// The name to show in the tab and status bar.
    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_owned())
    }

    /// The language id, if one was detected.
    pub fn language(&self) -> Option<&str> {
        self.language_id.as_deref()
    }

    /// The string one indent level inserts in this document.
    pub fn indent_unit(&self) -> String {
        self.settings.indent_unit()
    }

    /// Removes trailing horizontal whitespace (`' '` and `'\t'`) from every
    /// line as one undo step, clamping selections in `view` and returning how
    /// many lines changed.
    pub fn trim_trailing_whitespace(&mut self, view: &mut View, now_ms: u64) -> usize {
        let mut changes = Vec::new();
        for line in 0..self.buffer.line_count() {
            let text = line_text(&self.buffer, line);
            let trimmed = text.trim_end_matches([' ', '\t']);
            if trimmed.len() == text.len() {
                continue;
            }
            let from_utf16: u32 = trimmed.chars().map(|c| c.len_utf16() as u32).sum();
            let to_utf16: u32 = text.chars().map(|c| c.len_utf16() as u32).sum();
            changes.push(deco_core::Change::delete(deco_core::Range::new(
                Position::new(line as u32, from_utf16),
                Position::new(line as u32, to_utf16),
            )));
        }
        let count = changes.len();
        if count == 0 {
            return 0;
        }
        let Ok(transaction) = Transaction::new(changes) else {
            return 0;
        };
        let before = view.selections.clone();
        let inverse = self.apply(&transaction);
        self.auto_whitespace.clear();
        let clamped: Vec<deco_core::Selection> = before
            .iter()
            .map(|s| {
                deco_core::Selection::new(
                    self.buffer.clamp_position(s.anchor),
                    self.buffer.clamp_position(s.active),
                )
            })
            .collect();
        let after = SelectionSet::from_vec(clamped, before.primary_index());
        view.selections = after.clone();
        self.history.record(
            inverse,
            deco_core::EditKind::Discrete,
            before,
            after,
            now_ms,
        );
        self.dirty = true;
        count
    }
}

/// The visible window onto a document, plus this view's cursors.
///
/// A view is per pane rather than per document: the same file in two panes has
/// two independent cursors and scroll positions, so these are not stored on
/// [`Document`].
#[derive(Debug, Clone)]
pub struct View {
    /// The cursors.
    pub selections: SelectionSet,
    /// The first visible line.
    pub scroll_top: usize,
    /// Which wrapped row of [`View::scroll_top`] is the first on screen.
    ///
    /// Zero unless the line is wrapped and the window starts partway down it.
    /// The scroll position is anchored to a document line and a row within it,
    /// rather than to a row count from the top of the file. A row count would
    /// require wrapping the whole file on every keystroke to locate the window.
    /// With this anchor, scrolling and drawing cost is proportional to the window
    /// height.
    pub scroll_row: usize,
    /// The leftmost visible display column.
    ///
    /// Not used while wrapping, because no text extends past the right edge.
    pub scroll_left: usize,
    /// Height of the text area in lines.
    pub height: usize,
    /// Width of the text area in columns.
    pub width: usize,
    /// Columns this group leaves for text: its own width less its gutter.
    ///
    /// Determined by the layout (how many groups are on screen and how wide a
    /// gutter this document needs). [`crate::Session::resize`] computes it from
    /// [`crate::layout`] so that wrapping and drawing use the same value. Zero
    /// means "not laid out yet" and disables wrapping.
    pub text_width: usize,
    /// Any chord waiting for its second keypress.
    pub chord: deco_keymap::ChordState,
}

impl Default for View {
    fn default() -> Self {
        Self {
            selections: SelectionSet::default(),
            scroll_top: 0,
            scroll_row: 0,
            scroll_left: 0,
            height: 24,
            width: 80,
            text_width: 0,
            chord: deco_keymap::ChordState::new(),
        }
    }
}

/// One document line as a string, or empty past the end of the buffer.
fn line_text(buffer: &Buffer, line: usize) -> String {
    buffer
        .line_content(line)
        .map(|slice| slice.to_string())
        .unwrap_or_default()
}

/// One row on screen: which document line it shows, and which part of it.
///
/// A line that is not wrapped produces exactly one of these, so a renderer
/// handles wrapped and unwrapped lines the same way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualRow {
    /// The document line.
    pub line: usize,
    /// Which row of that line this is, counting from zero.
    ///
    /// Row zero shows the line number. A continuation row leaves the gutter
    /// blank, because repeating the number would suggest a separate line.
    pub row: usize,
    /// UTF-16 column the row starts at.
    pub start: u32,
    /// UTF-16 column the next row starts at, or `None` on a line's last row,
    /// which runs to the end of the line.
    pub end: Option<u32>,
    /// Number of blank display columns before this row's text.
    ///
    /// Zero on a line's first row. `editor.wrappingIndent` determines the value
    /// for other rows. The renderer must draw exactly this indent, or the text
    /// will not be where the wrap computation placed it.
    pub indent: usize,
}

impl VisualRow {
    /// Whether this row carries the line's number.
    pub fn numbered(&self) -> bool {
        self.row == 0
    }

    /// Whether `column` falls on this row.
    ///
    /// The end is exclusive, except on a line's last row, where a caret one past
    /// the final character belongs to this row because there is no next row.
    pub fn holds(&self, column: u32) -> bool {
        column >= self.start && self.end.is_none_or(|end| column < end)
    }
}

impl View {
    /// The column this view wraps at, or zero when it does not wrap.
    ///
    /// `editor.wordWrap` decides which of the two widths applies: `"on"` uses
    /// the window width, `"wordWrapColumn"` ignores it, and `"bounded"` uses the
    /// narrower of the two. `"bounded"` keeps prose readable on a wide screen
    /// and avoids wrapping twice on a narrow one.
    pub fn wrap_column(&self, settings: &EditorSettings) -> usize {
        // Zero width means this group has not been laid out yet, or the frontend
        // does not wrap (see `Session::frontend_wraps`). In both cases nothing is
        // wrapped, including for `wordWrapColumn`. Wrapping in the session while
        // the frontend draws one line per row would scroll and move the caret by
        // rows that are not drawn.
        if self.text_width == 0 {
            return 0;
        }
        match settings.word_wrap {
            deco_config::WordWrap::Off => 0,
            deco_config::WordWrap::On => self.text_width,
            deco_config::WordWrap::WordWrapColumn => settings.word_wrap_column,
            deco_config::WordWrap::Bounded => settings.word_wrap_column.min(self.text_width),
        }
    }

    /// Where a document line is broken, or a single row when it is not wrapped.
    pub fn row_starts(&self, buffer: &Buffer, settings: &EditorSettings, line: usize) -> Vec<u32> {
        let wrap = self.wrap_column(settings);
        if wrap == 0 {
            return vec![0];
        }
        let text = line_text(buffer, line);
        let indent = self.wrapping_indent_of(&text, settings, wrap);
        deco_core::wrap::row_starts(&text, wrap, settings.tab_size, indent)
    }

    /// How far this line's continuation rows are pushed in.
    ///
    /// `editor.wrappingIndent` determines this from the line's leading
    /// whitespace, so it is measured here from the text rather than resolved
    /// once with the other settings.
    fn wrapping_indent_of(&self, text: &str, settings: &EditorSettings, wrap: usize) -> usize {
        let leading: String = text.chars().take_while(|c| c.is_whitespace()).collect();
        let columns = deco_core::wrap::width_between(
            &leading,
            0,
            leading.chars().map(|c| c.len_utf16() as u32).sum(),
            settings.tab_size,
        );
        settings.wrapping_prefix(columns, wrap)
    }

    /// How far the row `position` sits on is pushed in.
    ///
    /// Zero on a line's first row, which starts where the line starts.
    pub fn row_indent(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        position: Position,
    ) -> usize {
        let wrap = self.wrap_column(settings);
        if wrap == 0 {
            return 0;
        }
        let line = position.line as usize;
        let starts = self.row_starts(buffer, settings, line);
        if deco_core::wrap::row_of(&starts, position.character) == 0 {
            return 0;
        }
        self.wrapping_indent_of(&line_text(buffer, line), settings, wrap)
    }

    /// How many rows a document line occupies.
    fn line_rows(&self, buffer: &Buffer, settings: &EditorSettings, line: usize) -> usize {
        self.row_starts(buffer, settings, line).len()
    }

    /// Which row of its line `position` sits on.
    pub fn row_of(&self, buffer: &Buffer, settings: &EditorSettings, position: Position) -> usize {
        let starts = self.row_starts(buffer, settings, position.line as usize);
        deco_core::wrap::row_of(&starts, position.character)
    }

    /// The rows on screen, from the scroll anchor down.
    ///
    /// Shorter than the height only at the end of the document. The cost is
    /// proportional to the window height, not the file length, which is why the
    /// anchor is a line rather than a row count.
    pub fn visible_rows(&self, buffer: &Buffer, settings: &EditorSettings) -> Vec<VisualRow> {
        let wrap = self.wrap_column(settings);
        let mut rows = Vec::with_capacity(self.height);
        let mut line = self.scroll_top;
        let mut row = self.scroll_row;
        while rows.len() < self.height && line < buffer.line_count() {
            let starts = self.row_starts(buffer, settings, line);
            if row >= starts.len() {
                // The anchor points past the end of a line that has since been
                // shortened by an edit or by a wider window.
                line += 1;
                row = 0;
                continue;
            }
            let (start, end) = deco_core::wrap::row_range(&starts, row);
            rows.push(VisualRow {
                line,
                row,
                start,
                end,
                indent: if row == 0 || wrap == 0 {
                    0
                } else {
                    self.wrapping_indent_of(&line_text(buffer, line), settings, wrap)
                },
            });
            row += 1;
            if row >= starts.len() {
                line += 1;
                row = 0;
            }
        }
        rows
    }

    /// The position shown at screen row `row` of this view, counted from its
    /// top, and display column `col` of the text, counted from where the text
    /// starts (after the gutter): where a click there puts the caret.
    ///
    /// A column past a row's last character is that row's end, and a row
    /// below the last line is the document's end, as a click there does in VS
    /// Code. A column inside a wide character or a tab is that character.
    pub fn position_at(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        row: usize,
        col: usize,
    ) -> Position {
        let visible = self.visible_rows(buffer, settings);
        let Some(visual) = visible.get(row) else {
            return buffer.end_position();
        };
        let text = line_text(buffer, visual.line);
        let character = deco_core::wrap::column_in_row_from(
            &text,
            visual.start,
            visual.end,
            col.saturating_sub(visual.indent),
            settings.tab_size,
            visual.indent,
        );
        Position::new(visual.line as u32, character)
    }

    /// Scrolls by `rows` screen rows, down for a positive count, without
    /// moving the caret: what the mouse wheel does. Stops at the first row and
    /// at the last line's last row.
    pub fn scroll_by(&mut self, buffer: &Buffer, settings: &EditorSettings, rows: isize) {
        let last = buffer.line_count().saturating_sub(1);
        if rows > 0 {
            for _ in 0..rows {
                let count = self.line_rows(buffer, settings, self.scroll_top);
                if self.scroll_row + 1 < count {
                    self.scroll_row += 1;
                } else if self.scroll_top < last {
                    self.scroll_top += 1;
                    self.scroll_row = 0;
                } else {
                    break;
                }
            }
        } else {
            for _ in 0..rows.unsigned_abs() {
                if self.scroll_row > 0 {
                    self.scroll_row -= 1;
                } else if self.scroll_top > 0 {
                    self.scroll_top -= 1;
                    self.scroll_row = self
                        .line_rows(buffer, settings, self.scroll_top)
                        .saturating_sub(1);
                } else {
                    break;
                }
            }
        }
    }

    /// Scrolls the minimum amount needed to bring the primary cursor into view,
    /// honouring `editor.cursorSurroundingLines`.
    pub fn reveal_cursor(&mut self, buffer: &Buffer, settings: &EditorSettings) {
        if self.wrap_column(settings) == 0 {
            self.scroll_row = 0;
            self.reveal_cursor_unwrapped(buffer, settings);
            return;
        }
        self.reveal_cursor_wrapped(buffer, settings);
    }

    fn reveal_cursor_unwrapped(&mut self, buffer: &Buffer, settings: &EditorSettings) {
        let line = self.selections.primary().active.line as usize;
        let margin = settings
            .cursor_surrounding_lines
            .min(self.height.saturating_sub(1) / 2);

        if line < self.scroll_top + margin {
            self.scroll_top = line.saturating_sub(margin);
        }
        let last_visible = self.scroll_top + self.height.saturating_sub(1);
        if line + margin > last_visible {
            self.scroll_top = line + margin + 1 - self.height.max(1);
        }

        // Never scroll past the end unless the setting explicitly allows it.
        if !settings.scroll_beyond_last_line {
            let max_top = buffer.line_count().saturating_sub(self.height.max(1));
            self.scroll_top = self.scroll_top.min(max_top);
        }
    }

    /// The same in rows rather than lines.
    ///
    /// Every walk here is bounded by the window height. If the cursor is further
    /// away, the view is re-anchored at the cursor instead of counting rows to
    /// it.
    fn reveal_cursor_wrapped(&mut self, buffer: &Buffer, settings: &EditorSettings) {
        let cursor = buffer.clamp_position(self.selections.primary().active);
        let at = (cursor.line as usize, self.row_of(buffer, settings, cursor));
        let margin = settings
            .cursor_surrounding_lines
            .min(self.height.saturating_sub(1) / 2);
        let last = self.height.saturating_sub(1);

        // `None` when the cursor is above the anchor or more than a window height
        // below it. In both cases the view is re-anchored at the cursor.
        match self.rows_to(buffer, settings, at) {
            Some(distance) if distance >= margin && distance + margin <= last => {}
            Some(distance) if distance + margin > last => {
                let (line, row) = self.back(buffer, settings, at, last.saturating_sub(margin));
                self.scroll_top = line;
                self.scroll_row = row;
            }
            _ => {
                let (line, row) = self.back(buffer, settings, at, margin);
                self.scroll_top = line;
                self.scroll_row = row;
            }
        }

        if !settings.scroll_beyond_last_line {
            // The window may scroll until its last row is the document's last
            // row. That position is found by walking back from the end, which
            // costs the window height rather than the file length.
            let last_line = buffer.line_count().saturating_sub(1);
            let end = (
                last_line,
                self.line_rows(buffer, settings, last_line)
                    .saturating_sub(1),
            );
            let furthest = self.back(buffer, settings, end, last);
            if (self.scroll_top, self.scroll_row) > furthest {
                (self.scroll_top, self.scroll_row) = furthest;
            }
        }
    }

    /// How many rows from the anchor down to `to`, or `None` when `to` is above
    /// the anchor or more than a window away from it.
    fn rows_to(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        to: (usize, usize),
    ) -> Option<usize> {
        if to < (self.scroll_top, self.scroll_row) {
            return None;
        }
        let mut rows = 0usize;
        let mut line = self.scroll_top;
        let mut row = self.scroll_row;
        while (line, row) != to {
            if rows > self.height || line >= buffer.line_count() {
                return None;
            }
            row += 1;
            if row >= self.line_rows(buffer, settings, line) {
                line += 1;
                row = 0;
            }
            rows += 1;
        }
        Some(rows)
    }

    /// The anchor `count` rows above `from`, stopping at the start of the file.
    fn back(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        from: (usize, usize),
        count: usize,
    ) -> (usize, usize) {
        let (mut line, mut row) = from;
        for _ in 0..count {
            if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                row = self.line_rows(buffer, settings, line).saturating_sub(1);
            } else {
                break;
            }
        }
        (line, row)
    }

    /// The UTF-16 columns `position`'s own row covers.
    pub fn row_bounds(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        position: Position,
    ) -> (u32, Option<u32>) {
        let starts = self.row_starts(buffer, settings, position.line as usize);
        let row = deco_core::wrap::row_of(&starts, position.character);
        deco_core::wrap::row_range(&starts, row)
    }

    /// Which column of the text area `position` is drawn in.
    ///
    /// A vertical motion keeps this value constant. It is a column **on screen**,
    /// including the row's indent. A column measured from the line's start would
    /// not correspond to a screen position. A column measured from the row's
    /// text would make `down` move sideways whenever two rows have different
    /// indents, which `editor.wrappingIndent` produces.
    pub fn goal_column(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        position: Position,
    ) -> usize {
        let (start, _) = self.row_bounds(buffer, settings, position);
        let indent = self.row_indent(buffer, settings, position);
        indent
            + deco_core::wrap::width_between_from(
                &line_text(buffer, position.line as usize),
                start,
                position.character,
                settings.tab_size,
                indent,
            )
    }

    /// The position `count` rows away from `from`, keeping `goal` display columns
    /// into the row.
    ///
    /// Moves by rows, not lines: with wrapping on, one press of `down` moves one
    /// visible row. Moving by line would skip all rows of the current line,
    /// which in prose can be most of a paragraph.
    pub fn step_rows(
        &self,
        buffer: &Buffer,
        settings: &EditorSettings,
        from: Position,
        down: bool,
        count: usize,
        goal: usize,
    ) -> Position {
        let mut line = from.line as usize;
        let mut row = self.row_of(buffer, settings, from);
        for _ in 0..count {
            if down {
                let rows = self.line_rows(buffer, settings, line);
                if row + 1 < rows {
                    row += 1;
                } else if line + 1 < buffer.line_count() {
                    line += 1;
                    row = 0;
                } else {
                    // Already on the last row of the last line. Stopping here
                    // rather than at the end of the document matches what `down`
                    // does when wrapping is off.
                    break;
                }
            } else if row > 0 {
                row -= 1;
            } else if line > 0 {
                line -= 1;
                row = self.line_rows(buffer, settings, line).saturating_sub(1);
            } else {
                break;
            }
        }

        let text = line_text(buffer, line);
        let starts = self.row_starts(buffer, settings, line);
        let (start, end) = deco_core::wrap::row_range(&starts, row);
        let indent = if row == 0 {
            0
        } else {
            self.wrapping_indent_of(&text, settings, self.wrap_column(settings))
        };
        // `goal` is a column of the text area, so the target row's indent is
        // subtracted from it. Using the same offset into rows with different
        // indents would move the caret sideways. A goal inside the indent maps
        // to the row's first character, the nearest available column.
        let character = deco_core::wrap::column_in_row_from(
            &text,
            start,
            end,
            goal.saturating_sub(indent),
            settings.tab_size,
            indent,
        );
        Position::new(line as u32, character)
    }

    /// The range of lines currently visible.
    ///
    /// Counts one row per line, so it over-reports while wrapping: a window four
    /// rows tall may show one line. Renderers should use the wrap-aware
    /// [`View::visible_rows`].
    pub fn visible_lines(&self, buffer: &Buffer) -> std::ops::Range<usize> {
        let end = (self.scroll_top + self.height).min(buffer.line_count());
        self.scroll_top.min(end)..end
    }

    /// The primary cursor's position.
    pub fn cursor(&self) -> Position {
        self.selections.primary().active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> EditorSettings {
        EditorSettings::default()
    }

    /// The text a server has after applying `changes` to `text` one after
    /// another, as LSP defines incremental changes: each range in the
    /// coordinates the previous change left.
    fn as_a_server_applies(text: &str, changes: &[deco_lsp::sync::ContentChange]) -> String {
        let mut server = Buffer::from_text(text);
        for change in changes {
            let deco_lsp::sync::ContentChange::Incremental { range, text } = change else {
                panic!("only ranges are recorded: {change:?}");
            };
            let one = Transaction::single(deco_core::Change::replace(*range, text.clone()));
            server.apply(&one);
        }
        server.text()
    }

    #[test]
    fn the_recorded_changes_rebuild_the_text_a_server_must_have() {
        // Pseudo-random edits, fixed by the seed so a failure repeats: several
        // carets at once, two at one place, deletions across lines, ranges
        // past the end, and text outside the BMP, whose UTF-16 positions
        // differ from its char positions.
        let pieces = ["a", "", "\n", "é", "😀", "xy\nz", "\n\n"];
        let mut seed: u64 = 0x5eed;
        let mut next = |bound: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % bound.max(1)
        };
        let start = "fn main() {\n    😀 é\n}\n";
        let mut document = Document::from_file(PathBuf::from("/w/a.rs"), start, settings());
        let mut sent = start.to_owned();
        for round in 0..400 {
            let lines = document.buffer.line_count() as u64;
            let mut changes = Vec::new();
            for _ in 0..=next(3) {
                let line = next(lines + 1) as u32;
                let character = next(6) as u32;
                let at = deco_core::Position::new(line, character);
                let end =
                    deco_core::Position::new(line + next(2) as u32, character + next(3) as u32);
                let text = pieces[next(pieces.len() as u64) as usize].to_owned();
                changes.push(deco_core::Change::replace(
                    deco_core::Range::new(at, end.max(at)),
                    text,
                ));
            }
            // Overlapping ranges are refused by `Transaction::new`, as they are
            // for every caller; only the ones it accepts are edits.
            let Ok(transaction) = Transaction::new(changes) else {
                continue;
            };
            document.apply(&transaction);
            if round % 7 == 0 {
                let recorded = document.take_sync_changes().expect("all recorded");
                sent = as_a_server_applies(&sent, &recorded);
                assert_eq!(sent, document.buffer.text(), "after round {round}");
            }
        }
    }

    #[test]
    fn an_unrecorded_edit_asks_for_the_whole_text_once() {
        let mut document = Document::from_file(PathBuf::from("/w/a.rs"), "a\n", settings());
        document.apply(&Transaction::single(deco_core::Change::insert(
            deco_core::Position::new(0, 1),
            "b".to_owned(),
        )));
        // An undo changes the buffer without going through `apply`.
        document.invalidate();
        assert_eq!(document.take_sync_changes(), None);
        assert_eq!(
            document.take_sync_changes(),
            Some(Vec::new()),
            "recording again from the text just sent"
        );
    }

    #[test]
    fn detects_languages_from_extensions() {
        assert_eq!(language_for_path(Path::new("src/main.rs")), Some("rust"));
        assert_eq!(
            language_for_path(Path::new("a/b.TSX")),
            Some("typescriptreact")
        );
        assert_eq!(language_for_path(Path::new("x.unknown")), None);
        assert_eq!(language_for_path(Path::new("noext")), None);
    }

    #[test]
    fn detects_languages_from_whole_filenames() {
        assert_eq!(language_for_path(Path::new("/w/Cargo.toml")), Some("toml"));
        assert_eq!(
            language_for_path(Path::new("/w/Makefile")),
            Some("makefile")
        );
        assert_eq!(
            language_for_path(Path::new("/w/Dockerfile")),
            Some("dockerfile")
        );
    }

    #[test]
    fn knows_line_comment_tokens() {
        assert_eq!(line_comment_token(Some("rust")), Some("//"));
        assert_eq!(line_comment_token(Some("python")), Some("#"));
        assert_eq!(line_comment_token(Some("lua")), Some("--"));
        assert_eq!(line_comment_token(Some("html")), None);
        assert_eq!(line_comment_token(None), None);
    }

    #[test]
    fn a_document_from_a_file_picks_up_its_language() {
        let doc = Document::from_file(PathBuf::from("/w/main.rs"), "fn main() {}", settings());
        assert_eq!(doc.language(), Some("rust"));
        assert_eq!(doc.title(), "main.rs");
        assert!(!doc.dirty);
    }

    #[test]
    fn an_untitled_document_is_named_untitled() {
        assert_eq!(Document::untitled(settings()).title(), "Untitled");
    }

    #[test]
    fn files_eol_auto_keeps_the_documents_own_line_ending() {
        let doc = Document::from_file(PathBuf::from("/w/a.txt"), "a\r\nb\r\n", settings());
        assert_eq!(doc.buffer.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.buffer.to_disk_string(), "a\r\nb\r\n");
    }

    /// `settings()` with `files.eol` set to `eol`.
    fn settings_with_eol(eol: deco_config::EolSetting) -> EditorSettings {
        EditorSettings { eol, ..settings() }
    }

    #[test]
    fn files_eol_leaves_an_existing_files_own_line_ending_alone() {
        // Opening a CRLF file with `"files.eol": "\n"` must not rewrite every
        // line.
        let doc = Document::from_file(
            PathBuf::from("/w/a.txt"),
            "a\r\nb\r\n",
            settings_with_eol(deco_config::EolSetting::Lf),
        );
        assert_eq!(doc.buffer.line_ending(), LineEnding::Crlf);
        assert_eq!(doc.buffer.to_disk_string(), "a\r\nb\r\n");

        let doc = Document::from_file(
            PathBuf::from("/w/b.txt"),
            "a\nb\n",
            settings_with_eol(deco_config::EolSetting::Crlf),
        );
        assert_eq!(doc.buffer.line_ending(), LineEnding::Lf);
        assert_eq!(doc.buffer.to_disk_string(), "a\nb\n");
    }

    #[test]
    fn files_eol_decides_for_a_file_with_no_line_ending_to_keep() {
        // Nothing to detect, so the setting applies. This is what "the default
        // end of line character" means.
        for (text, expected) in [("", LineEnding::Crlf), ("one line", LineEnding::Crlf)] {
            let doc = Document::from_file(
                PathBuf::from("/w/a.txt"),
                text,
                settings_with_eol(deco_config::EolSetting::Crlf),
            );
            assert_eq!(doc.buffer.line_ending(), expected, "for {text:?}");
        }
    }

    #[test]
    fn files_eol_gives_an_untitled_buffer_its_line_ending() {
        let doc = Document::untitled(settings_with_eol(deco_config::EolSetting::Crlf));
        assert_eq!(doc.buffer.line_ending(), LineEnding::Crlf);
        let doc = Document::untitled(settings_with_eol(deco_config::EolSetting::Lf));
        assert_eq!(doc.buffer.line_ending(), LineEnding::Lf);
    }

    #[test]
    fn an_untitled_buffer_falls_back_to_the_platform_under_auto() {
        let doc = Document::untitled(settings_with_eol(deco_config::EolSetting::Auto));
        assert_eq!(doc.buffer.line_ending(), LineEnding::platform_default());
    }

    #[test]
    fn revealing_the_cursor_scrolls_the_minimum_needed() {
        let buffer = Buffer::from_text(&"x\n".repeat(100));
        let mut view = View {
            height: 10,
            ..Default::default()
        };

        view.selections = SelectionSet::caret(Position::new(50, 0));
        view.reveal_cursor(&buffer, &settings());
        assert_eq!(
            view.scroll_top, 41,
            "should scroll just enough to show line 50"
        );

        // Already visible: nothing moves.
        let before = view.scroll_top;
        view.selections = SelectionSet::caret(Position::new(45, 0));
        view.reveal_cursor(&buffer, &settings());
        assert_eq!(view.scroll_top, before);
    }

    #[test]
    fn revealing_the_cursor_scrolls_back_up() {
        let buffer = Buffer::from_text(&"x\n".repeat(100));
        let mut view = View {
            height: 10,
            scroll_top: 50,
            ..Default::default()
        };
        view.selections = SelectionSet::caret(Position::new(20, 0));
        view.reveal_cursor(&buffer, &settings());
        assert_eq!(view.scroll_top, 20);
    }

    #[test]
    fn cursor_surrounding_lines_keeps_a_margin() {
        let buffer = Buffer::from_text(&"x\n".repeat(100));
        let mut settings = settings();
        settings.cursor_surrounding_lines = 3;
        let mut view = View {
            height: 10,
            scroll_top: 50,
            ..Default::default()
        };

        view.selections = SelectionSet::caret(Position::new(50, 0));
        view.reveal_cursor(&buffer, &settings);
        assert_eq!(
            view.scroll_top, 47,
            "three lines of context above the cursor"
        );
    }

    #[test]
    fn visible_lines_never_run_past_the_buffer() {
        let buffer = Buffer::from_text("a\nb\nc");
        let view = View {
            height: 50,
            scroll_top: 0,
            ..Default::default()
        };
        assert_eq!(view.visible_lines(&buffer), 0..3);
    }

    // ---- Wrapping ---------------------------------------------------------

    /// Settings that wrap at the window's width.
    fn wrapping() -> EditorSettings {
        EditorSettings {
            word_wrap: deco_config::WordWrap::On,
            ..EditorSettings::default()
        }
    }

    /// A view `text_width` columns wide and `height` rows tall.
    fn view(text_width: usize, height: usize) -> View {
        View {
            text_width,
            height,
            ..Default::default()
        }
    }

    #[test]
    fn wrapping_off_leaves_a_line_as_one_row() {
        let buffer = Buffer::from_text(&"x".repeat(200));
        let view = view(20, 5);
        assert_eq!(view.wrap_column(&EditorSettings::default()), 0);
        let rows = view.visible_rows(&buffer, &EditorSettings::default());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].start, 0);
        assert_eq!(rows[0].end, None, "the row runs to the end of the line");
    }

    #[test]
    fn a_wrapped_line_occupies_several_rows() {
        let buffer = Buffer::from_text("aaaaa bbbbb ccccc\nshort\n");
        let rows = view(6, 10).visible_rows(&buffer, &wrapping());
        let shape: Vec<(usize, usize)> = rows.iter().map(|r| (r.line, r.row)).collect();
        assert_eq!(shape, [(0, 0), (0, 1), (0, 2), (1, 0), (2, 0)]);
        assert!(rows[0].numbered() && !rows[1].numbered());
    }

    #[test]
    fn bounded_takes_whichever_of_the_two_widths_is_narrower() {
        let settings = EditorSettings {
            word_wrap: deco_config::WordWrap::Bounded,
            word_wrap_column: 40,
            ..EditorSettings::default()
        };
        assert_eq!(view(100, 5).wrap_column(&settings), 40, "the column");
        assert_eq!(view(20, 5).wrap_column(&settings), 20, "the window");
    }

    #[test]
    fn a_wrap_column_ignores_the_window() {
        // With `wordWrapColumn`, text keeps a fixed width on a wide screen
        // instead of spanning the whole window.
        let settings = EditorSettings {
            word_wrap: deco_config::WordWrap::WordWrapColumn,
            word_wrap_column: 30,
            ..EditorSettings::default()
        };
        assert_eq!(view(200, 5).wrap_column(&settings), 30);
    }

    #[test]
    fn the_window_can_start_partway_down_a_wrapped_line() {
        let buffer = Buffer::from_text("aaaaa bbbbb ccccc\n");
        let mut view = view(6, 2);
        view.scroll_row = 1;
        let rows = view.visible_rows(&buffer, &wrapping());
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].line, rows[0].row), (0, 1));
        assert_eq!((rows[1].line, rows[1].row), (0, 2));
    }

    #[test]
    fn revealing_a_caret_further_down_its_own_line_scrolls_by_rows() {
        // Anchoring on the line would show the line's first row with the caret
        // several rows below the bottom of the window.
        let buffer = Buffer::from_text(&format!("{}\n", "word ".repeat(20)));
        let mut view = view(10, 4);
        view.selections = SelectionSet::caret(Position::new(0, 95));
        view.reveal_cursor(&buffer, &wrapping());
        assert_eq!(view.scroll_top, 0, "still the only line");
        assert!(view.scroll_row > 0, "but not its first row");

        let rows = view.visible_rows(&buffer, &wrapping());
        assert!(
            rows.iter().any(|row| row.holds(95)),
            "the caret's row is on screen: {rows:?}"
        );
    }

    #[test]
    fn revealing_a_caret_above_the_window_scrolls_back_by_rows() {
        let buffer = Buffer::from_text(&format!("{}\n", "word ".repeat(20)));
        let mut view = view(10, 4);
        view.scroll_row = 8;
        view.selections = SelectionSet::caret(Position::new(0, 2));
        view.reveal_cursor(&buffer, &wrapping());
        assert_eq!((view.scroll_top, view.scroll_row), (0, 0));
    }

    #[test]
    fn an_anchor_past_the_end_of_a_shortened_line_recovers() {
        // An edit or a wider window can leave the anchor at a row the line no
        // longer has. Drawing nothing would look like a hang.
        let buffer = Buffer::from_text("short\nsecond\nthird\n");
        let mut view = view(20, 3);
        view.scroll_row = 7;
        let rows = view.visible_rows(&buffer, &wrapping());
        assert_eq!(
            rows.iter().map(|r| r.line).collect::<Vec<_>>(),
            [1, 2, 3],
            "carries on from the next line"
        );
    }

    #[test]
    fn the_last_row_of_the_file_can_be_scrolled_to_and_no_further() {
        // Clamping to `line_count - height`, as the unwrapped path does, would
        // leave rows below the bottom of the window. A wrapped file has more
        // rows than lines, so counting in lines stops too early.
        let buffer = Buffer::from_text(&format!("{}\n", "word ".repeat(20)));
        let mut view = view(10, 4);
        let settings = EditorSettings {
            scroll_beyond_last_line: false,
            ..wrapping()
        };
        view.selections = SelectionSet::caret(buffer.end_position());
        view.reveal_cursor(&buffer, &settings);

        let rows = view.visible_rows(&buffer, &settings);
        assert_eq!(rows.len(), 4, "the window is full: {rows:?}");
        let last = rows.last().unwrap();
        assert_eq!(last.line, buffer.line_count() - 1);
        assert_eq!(last.end, None, "and it is that line's last row");
    }

    #[test]
    fn scroll_beyond_last_line_lets_the_window_run_past_the_end() {
        let buffer = Buffer::from_text(&format!("{}\n", "word ".repeat(20)));
        let mut view = view(10, 6);
        let settings = EditorSettings {
            scroll_beyond_last_line: true,
            ..wrapping()
        };
        view.scroll_row = 9;
        view.selections = SelectionSet::caret(Position::new(0, 95));
        view.reveal_cursor(&buffer, &settings);
        let rows = view.visible_rows(&buffer, &settings);
        assert!(rows.len() < 6, "the end of the file is on screen: {rows:?}");
    }

    #[test]
    fn a_goal_column_is_measured_within_the_row() {
        // Not from the start of the line. A goal counted from the line's start
        // would put every vertical motion through a wrapped paragraph at the
        // wrong column.
        let buffer = Buffer::from_text("aaaaa bbbbb ccccc\n");
        let view = view(6, 5);
        let settings = wrapping();
        assert_eq!(view.goal_column(&buffer, &settings, Position::new(0, 8)), 2);
    }

    #[test]
    fn stepping_down_a_row_stays_on_the_same_line() {
        let buffer = Buffer::from_text("aaaaa bbbbb ccccc\nnext\n");
        let view = view(6, 5);
        let settings = wrapping();
        let from = Position::new(0, 1);
        let next = view.step_rows(&buffer, &settings, from, true, 1, 1);
        assert_eq!(next, Position::new(0, 7), "the second row, one column in");
    }

    #[test]
    fn stepping_down_past_a_lines_last_row_reaches_the_next_line() {
        let buffer = Buffer::from_text("aaaaa bbbbb\nnext\n");
        let view = view(6, 5);
        let settings = wrapping();
        let next = view.step_rows(&buffer, &settings, Position::new(0, 7), true, 1, 0);
        assert_eq!(next, Position::new(1, 0));
    }

    #[test]
    fn stepping_stops_at_the_ends_of_the_document() {
        let buffer = Buffer::from_text("aaaaa bbbbb\n");
        let view = view(6, 5);
        let settings = wrapping();
        assert_eq!(
            view.step_rows(&buffer, &settings, Position::new(0, 0), false, 9, 0),
            Position::new(0, 0),
            "up from the first row"
        );
        let last = buffer.line_count() - 1;
        assert_eq!(
            view.step_rows(
                &buffer,
                &settings,
                Position::new(last as u32, 0),
                true,
                9,
                0
            )
            .line as usize,
            last,
            "down from the last"
        );
    }
}
