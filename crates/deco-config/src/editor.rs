//! A typed, resolved view of the settings the editor reads on hot paths.
//!
//! Resolving `Value`s by string key on every keystroke would be slow and
//! error-prone. [`EditorSettings::resolve`] resolves them once per document and
//! gives the rest of the editor plain fields. Settings are resolved per
//! language, so a Rust file and a Markdown file can get different values.

use crate::settings::Settings;

/// `editor.wordWrap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WordWrap {
    /// Never wrap.
    #[default]
    Off,
    /// Wrap at the viewport width.
    On,
    /// Wrap at `editor.wordWrapColumn`.
    WordWrapColumn,
    /// Wrap at the smaller of the viewport and `editor.wordWrapColumn`.
    Bounded,
}

/// `editor.wrappingIndent`.
///
/// The indentation of a continuation row. `Same` is VS Code's default. It keeps a
/// wrapped block of code visually aligned: without it, the second row of an
/// indented line starts at column zero, next to the unindented lines around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrappingIndent {
    /// Continuation rows start at column zero.
    None,
    /// As deep as the line's own indentation.
    #[default]
    Same,
    /// One level deeper than the line.
    Indent,
    /// Two levels deeper.
    DeepIndent,
}

impl WrappingIndent {
    /// Extra indent levels beyond the line's own, or `None` for column zero.
    fn extra_levels(self) -> Option<usize> {
        match self {
            Self::None => None,
            Self::Same => Some(0),
            Self::Indent => Some(1),
            Self::DeepIndent => Some(2),
        }
    }
}

/// `files.autoSave`.
///
/// deco honours `off` and `afterDelay`. The two focus-driven values are recognised
/// and **reported** as unsupported instead of being ignored: see
/// [`EditorSettings::unsupported`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoSave {
    /// Only when asked.
    #[default]
    Off,
    /// `files.autoSaveDelay` milliseconds after the last edit.
    AfterDelay,
    /// When the editor loses focus. Not honoured.
    OnFocusChange,
    /// When the window loses focus. Not honoured.
    OnWindowChange,
}

/// `editor.autoIndent`.
///
/// deco reads three of VS Code's five values and treats `advanced` and `full` as
/// `brackets`. Those two differ from `brackets` only through a *language
/// configuration* (the `indentationRules` an extension contributes), and deco does
/// not read language configurations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoIndent {
    /// A new line starts at column zero.
    None,
    /// A new line keeps the previous line's indentation.
    Keep,
    /// Like `Keep`, and one level deeper after an opening bracket.
    ///
    /// `advanced` and `full` resolve here. Both mean this plus rules from a language
    /// configuration, which deco does not have.
    #[default]
    Brackets,
}

/// `editor.autoClosingBrackets`.
///
/// Each value is a rule about *where* a bracket closes itself. The default is
/// conditional, not `always`, because closing a bracket in the middle of a word
/// turns `foo` into `f(o)oo`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoClosingBrackets {
    /// Wherever the caret is.
    Always,
    /// Before whitespace, the end of a line, or one of the characters a bracket
    /// naturally precedes.
    #[default]
    LanguageDefined,
    /// Only before whitespace or the end of a line.
    BeforeWhitespace,
    /// Never.
    Never,
}

/// The characters `languageDefined` will close a bracket in front of.
///
/// VS Code's `autoCloseBefore` default without its whitespace characters.
/// Whitespace is handled separately because the end of a line also counts as
/// whitespace here and is not a character.
const AUTO_CLOSE_BEFORE: &str = ";:.,=}])>";

impl AutoClosingBrackets {
    /// Whether a bracket typed before `next` should close itself.
    ///
    /// `next` is the character after the caret, or `None` at the end of a line.
    /// At the end of a line, every setting except `never` closes the bracket.
    pub fn closes_before(self, next: Option<char>) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::BeforeWhitespace => next.is_none_or(char::is_whitespace),
            Self::LanguageDefined => {
                next.is_none_or(|c| c.is_whitespace() || AUTO_CLOSE_BEFORE.contains(c))
            }
        }
    }
}

/// `editor.autoClosingDelete`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoClosingDelete {
    /// Delete the adjacent closing delimiter on backspace between an empty pair.
    #[default]
    Auto,
    /// Always delete the adjacent closing delimiter on backspace between an empty pair.
    Always,
    /// Delete only the character to the left of the caret.
    Never,
}

/// `editor.autoSurround`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoSurround {
    /// Wrap non-empty selections with both language brackets and quotes.
    #[default]
    LanguageDefined,
    /// Wrap non-empty selections with quotes only.
    Quotes,
    /// Wrap non-empty selections with brackets only.
    Brackets,
    /// Replace selections instead of wrapping them.
    Never,
}

impl AutoSurround {
    /// Whether typing `open` (paired with `close`) should wrap a selection.
    pub fn allows(self, open: char, close: char) -> bool {
        let is_quote = open == close;
        match self {
            Self::LanguageDefined => true,
            Self::Quotes => is_quote,
            Self::Brackets => !is_quote,
            Self::Never => false,
        }
    }
}

/// `editor.lineNumbers`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineNumbers {
    /// Hidden.
    Off,
    /// Absolute numbers.
    #[default]
    On,
    /// Numbers relative to the cursor line.
    Relative,
    /// Every tenth line.
    Interval,
}

/// `workbench.sideBar.location`.
///
/// Not a per-language setting. The side bar position is a property of the window,
/// so it must not change when the user switches to a tab of another language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SideBarLocation {
    /// Down the left edge, as VS Code opens.
    #[default]
    Left,
    /// Down the right edge.
    Right,
}

impl SideBarLocation {
    /// Reads `workbench.sideBar.location` out of the layered settings.
    ///
    /// A separate function, not a field on [`EditorSettings`]. That struct is
    /// resolved per document and per language, so a field there would apply
    /// language overrides such as `[rust]`, which must have no effect here.
    pub fn resolve(settings: &Settings) -> Self {
        match settings.get_str("workbench.sideBar.location", None) {
            Some("right") => Self::Right,
            _ => Self::Left,
        }
    }
}

/// `editor.renderWhitespace`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderWhitespace {
    /// Never.
    None,
    /// Only within selections.
    #[default]
    Selection,
    /// Only between words.
    Boundary,
    /// Only trailing whitespace.
    Trailing,
    /// Always.
    All,
}

/// `editor.cursorStyle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorStyle {
    /// A vertical bar.
    #[default]
    Line,
    /// A filled block.
    Block,
    /// An underline.
    Underline,
    /// A thin vertical bar.
    LineThin,
    /// A hollow block.
    BlockOutline,
    /// A thin underline.
    UnderlineThin,
}

/// `files.eol`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EolSetting {
    /// Keep whatever the file already uses.
    #[default]
    Auto,
    /// Always `\n`.
    Lf,
    /// Always `\r\n`.
    Crlf,
}

/// `editor.tabCompletion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabCompletion {
    /// Tab inserts indentation or advances active snippet stops only.
    #[default]
    Off,
    /// Tab expands a matching snippet prefix at the cursor.
    On,
    /// Tab expands matching user snippets only.
    OnlySnippets,
}

/// Settings the editor core and both frontends consult.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorSettings {
    /// `editor.tabSize`.
    pub tab_size: usize,
    /// `editor.insertSpaces`.
    pub insert_spaces: bool,
    /// `editor.detectIndentation`.
    pub detect_indentation: bool,
    /// `editor.wordSeparators`.
    pub word_separators: String,
    /// `editor.wordWrap`.
    pub word_wrap: WordWrap,
    /// `editor.wordWrapColumn`.
    pub word_wrap_column: usize,
    /// `editor.wrappingIndent`.
    pub wrapping_indent: WrappingIndent,
    /// `editor.autoClosingBrackets`.
    pub auto_closing_brackets: AutoClosingBrackets,
    /// `editor.autoClosingDelete`.
    pub auto_closing_delete: AutoClosingDelete,
    /// `editor.autoSurround`.
    pub auto_surround: AutoSurround,
    /// `editor.autoIndent`.
    pub auto_indent: AutoIndent,
    /// `editor.trimAutoWhitespace`.
    pub trim_auto_whitespace: bool,
    /// `editor.tabCompletion`.
    pub tab_completion: TabCompletion,
    /// `editor.renderControlCharacters`.
    pub render_control_characters: bool,
    /// `editor.unicodeHighlight.invisibleCharacters`.
    pub highlight_invisible_characters: bool,
    /// `files.encoding`: what a file without a byte order mark is read and
    /// written in.
    pub encoding: deco_encoding::Encoding,
    /// A `files.encoding` value deco does not implement, kept to report it.
    pub unknown_encoding: Option<String>,
    /// `files.autoSave`.
    pub auto_save: AutoSave,
    /// `files.autoSaveDelay`, in milliseconds.
    pub auto_save_delay: u64,
    /// `editor.lineNumbers`.
    pub line_numbers: LineNumbers,
    /// `editor.renderWhitespace`.
    pub render_whitespace: RenderWhitespace,
    /// `editor.cursorStyle`.
    pub cursor_style: CursorStyle,
    /// `editor.cursorSurroundingLines` — scrolloff.
    pub cursor_surrounding_lines: usize,
    /// `editor.scrollBeyondLastLine`.
    pub scroll_beyond_last_line: bool,
    /// `editor.rulers`.
    pub rulers: Vec<usize>,
    /// `editor.fontFamily`.
    pub font_family: String,
    /// `editor.fontSize`.
    pub font_size: f32,
    /// `editor.lineHeight`; `0` means "derive from the font size".
    pub line_height: f32,
    /// `workbench.colorTheme`.
    pub color_theme: String,
    /// `files.eol`.
    pub eol: EolSetting,
    /// `files.trimTrailingWhitespace`.
    pub trim_trailing_whitespace: bool,
    /// `files.insertFinalNewline`.
    pub insert_final_newline: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self::resolve(&Settings::with_defaults(), None)
    }
}

impl EditorSettings {
    /// Resolves the settings for a document of `language`.
    ///
    /// Unknown enum spellings fall back to the default instead of failing, so a
    /// typo in `settings.json` does not stop the editor from opening the file.
    /// VS Code behaves the same way.
    pub fn resolve(settings: &Settings, language: Option<&str>) -> Self {
        let s = settings;
        let l = language;
        Self {
            tab_size: s.get_u64("editor.tabSize", l).unwrap_or(4).clamp(1, 64) as usize,
            insert_spaces: s.get_bool("editor.insertSpaces", l).unwrap_or(true),
            detect_indentation: s.get_bool("editor.detectIndentation", l).unwrap_or(true),
            word_separators: s
                .get_str("editor.wordSeparators", l)
                .unwrap_or("`~!@#$%^&*()-=+[{]}\\|;:'\",.<>/?")
                .to_owned(),
            word_wrap: match s.get_str("editor.wordWrap", l) {
                Some("on") => WordWrap::On,
                Some("wordWrapColumn") => WordWrap::WordWrapColumn,
                Some("bounded") => WordWrap::Bounded,
                _ => WordWrap::Off,
            },
            word_wrap_column: s.get_u64("editor.wordWrapColumn", l).unwrap_or(80).max(1) as usize,
            auto_save: match s.get_str("files.autoSave", l) {
                Some("afterDelay") => AutoSave::AfterDelay,
                Some("onFocusChange") => AutoSave::OnFocusChange,
                Some("onWindowChange") => AutoSave::OnWindowChange,
                _ => AutoSave::Off,
            },
            // VS Code's default. Clamped to at least 100 ms. A value near zero would
            // save, and write to disk, on every keystroke.
            auto_save_delay: s.get_u64("files.autoSaveDelay", l).unwrap_or(1000).max(100),
            render_control_characters: s
                .get_bool("editor.renderControlCharacters", l)
                .unwrap_or(true),
            highlight_invisible_characters: s
                .get_bool("editor.unicodeHighlight.invisibleCharacters", l)
                .unwrap_or(true),
            encoding: s
                .get_str("files.encoding", l)
                .and_then(deco_encoding::Encoding::from_setting)
                .unwrap_or_default(),
            unknown_encoding: s
                .get_str("files.encoding", l)
                .filter(|value| deco_encoding::Encoding::from_setting(value).is_none())
                .map(str::to_owned),
            trim_auto_whitespace: s.get_bool("editor.trimAutoWhitespace", l).unwrap_or(true),
            tab_completion: match s.get_str("editor.tabCompletion", l) {
                Some("on") => TabCompletion::On,
                Some("onlySnippets") => TabCompletion::OnlySnippets,
                _ => TabCompletion::Off,
            },
            auto_indent: match s.get_str("editor.autoIndent", l) {
                Some("none") => AutoIndent::None,
                Some("keep") => AutoIndent::Keep,
                // `brackets`, `advanced`, `full`, and anything unrecognised.
                _ => AutoIndent::Brackets,
            },
            auto_closing_brackets: match s.get_str("editor.autoClosingBrackets", l) {
                Some("always") => AutoClosingBrackets::Always,
                Some("beforeWhitespace") => AutoClosingBrackets::BeforeWhitespace,
                Some("never") => AutoClosingBrackets::Never,
                _ => AutoClosingBrackets::LanguageDefined,
            },
            auto_closing_delete: match s.get_str("editor.autoClosingDelete", l) {
                Some("always") => AutoClosingDelete::Always,
                Some("never") => AutoClosingDelete::Never,
                _ => AutoClosingDelete::Auto,
            },
            auto_surround: match s.get_str("editor.autoSurround", l) {
                Some("quotes") => AutoSurround::Quotes,
                Some("brackets") => AutoSurround::Brackets,
                Some("never") => AutoSurround::Never,
                _ => AutoSurround::LanguageDefined,
            },
            wrapping_indent: match s.get_str("editor.wrappingIndent", l) {
                Some("none") => WrappingIndent::None,
                Some("indent") => WrappingIndent::Indent,
                Some("deepIndent") => WrappingIndent::DeepIndent,
                _ => WrappingIndent::Same,
            },
            line_numbers: match s.get_str("editor.lineNumbers", l) {
                Some("off") => LineNumbers::Off,
                Some("relative") => LineNumbers::Relative,
                Some("interval") => LineNumbers::Interval,
                _ => LineNumbers::On,
            },
            render_whitespace: match s.get_str("editor.renderWhitespace", l) {
                Some("none") => RenderWhitespace::None,
                Some("boundary") => RenderWhitespace::Boundary,
                Some("trailing") => RenderWhitespace::Trailing,
                Some("all") => RenderWhitespace::All,
                _ => RenderWhitespace::Selection,
            },
            cursor_style: match s.get_str("editor.cursorStyle", l) {
                Some("block") => CursorStyle::Block,
                Some("underline") => CursorStyle::Underline,
                Some("line-thin") => CursorStyle::LineThin,
                Some("block-outline") => CursorStyle::BlockOutline,
                Some("underline-thin") => CursorStyle::UnderlineThin,
                _ => CursorStyle::Line,
            },
            cursor_surrounding_lines: s.get_u64("editor.cursorSurroundingLines", l).unwrap_or(0)
                as usize,
            scroll_beyond_last_line: s.get_bool("editor.scrollBeyondLastLine", l).unwrap_or(true),
            rulers: s
                .get_as::<Vec<u64>>("editor.rulers", l)
                .unwrap_or_default()
                .into_iter()
                .map(|v| v as usize)
                .collect(),
            font_family: s
                .get_str("editor.fontFamily", l)
                .unwrap_or("monospace")
                .to_owned(),
            font_size: s
                .get_f64("editor.fontSize", l)
                .unwrap_or(14.0)
                .clamp(4.0, 200.0) as f32,
            line_height: s.get_f64("editor.lineHeight", l).unwrap_or(0.0).max(0.0) as f32,
            color_theme: s
                .get_str("workbench.colorTheme", None)
                .unwrap_or("Default Dark Modern")
                .to_owned(),
            eol: match s.get_str("files.eol", l) {
                Some("\n") => EolSetting::Lf,
                Some("\r\n") => EolSetting::Crlf,
                _ => EolSetting::Auto,
            },
            trim_trailing_whitespace: s
                .get_bool("files.trimTrailingWhitespace", l)
                .unwrap_or(false),
            insert_final_newline: s.get_bool("files.insertFinalNewline", l).unwrap_or(false),
        }
    }

    /// How far a continuation row of a line indented `leading` columns is pushed in.
    ///
    /// Capped at half the available `width`. Beyond that, a wrapped line is more
    /// indent than text, and a deeply nested line would wrap into a very narrow
    /// column. VS Code applies the same cap. When the cap is exceeded the indent is
    /// dropped, not shortened, because a partial indent aligns with nothing.
    pub fn wrapping_prefix(&self, leading: usize, width: usize) -> usize {
        let Some(levels) = self.wrapping_indent.extra_levels() else {
            return 0;
        };
        let prefix = leading + levels * self.tab_size.max(1);
        if prefix * 2 > width {
            0
        } else {
            prefix
        }
    }

    /// What these settings ask for that deco does not do, if anything.
    ///
    /// Reported through [`crate::Settings`]'s reader instead of being ignored, so
    /// the user learns that the setting has no effect. An unknown colour theme is
    /// reported the same way.
    pub fn unsupported(&self) -> Option<String> {
        if let Some(value) = &self.unknown_encoding {
            return Some(format!(
                "`files.encoding: \"{value}\"` is not one deco reads; files are read as UTF-8. \
                 deco reads utf8, utf8bom, utf16le, utf16be, windows1252, iso88591, shiftjis \
                 and eucjp"
            ));
        }
        let value = match self.auto_save {
            AutoSave::OnFocusChange => "onFocusChange",
            AutoSave::OnWindowChange => "onWindowChange",
            _ => return None,
        };
        Some(format!(
            "`files.autoSave: \"{value}\"` is not honoured; deco does `off` and \
             `afterDelay`, so nothing is saved automatically"
        ))
    }

    /// The string one indent level inserts.
    pub fn indent_unit(&self) -> String {
        if self.insert_spaces {
            " ".repeat(self.tab_size)
        } else {
            "\t".to_owned()
        }
    }

    /// The rendered line height, deriving it from the font size when
    /// `editor.lineHeight` is left at 0.
    pub fn effective_line_height(&self) -> f32 {
        if self.line_height > 0.0 {
            self.line_height
        } else {
            // VS Code's heuristic for "unset".
            (self.font_size * 1.5).round()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_defined_closes_before_whitespace_and_punctuation() {
        let mode = AutoClosingBrackets::LanguageDefined;
        assert!(mode.closes_before(None), "the end of a line");
        assert!(mode.closes_before(Some(' ')));
        assert!(mode.closes_before(Some(')')), "inside another bracket");
        assert!(mode.closes_before(Some(';')));
        assert!(
            !mode.closes_before(Some('o')),
            "in the middle of a word, `foo` would become `f(o)oo`"
        );
    }

    #[test]
    fn before_whitespace_is_stricter_than_language_defined() {
        let mode = AutoClosingBrackets::BeforeWhitespace;
        assert!(mode.closes_before(None));
        assert!(mode.closes_before(Some('\t')));
        assert!(
            !mode.closes_before(Some(')')),
            "which languageDefined allows"
        );
    }

    #[test]
    fn always_and_never_ignore_what_follows() {
        assert!(AutoClosingBrackets::Always.closes_before(Some('o')));
        assert!(!AutoClosingBrackets::Never.closes_before(None));
    }
    use crate::settings::Scope;

    fn resolve(user_json: &str, language: Option<&str>) -> EditorSettings {
        let mut settings = Settings::with_defaults();
        settings.load_layer(Scope::User, user_json).unwrap();
        EditorSettings::resolve(&settings, language)
    }

    #[test]
    fn defaults_resolve_to_vscode_values() {
        let s = EditorSettings::default();
        assert_eq!(s.tab_size, 4);
        assert!(s.insert_spaces);
        assert_eq!(s.word_wrap, WordWrap::Off);
        assert_eq!(s.line_numbers, LineNumbers::On);
        assert_eq!(s.render_whitespace, RenderWhitespace::Selection);
        assert_eq!(s.eol, EolSetting::Auto);
    }

    #[test]
    fn user_values_override_defaults() {
        let s = resolve(
            r#"{"editor.tabSize": 2, "editor.insertSpaces": false}"#,
            None,
        );
        assert_eq!(s.tab_size, 2);
        assert!(!s.insert_spaces);
    }

    #[test]
    fn language_specific_values_are_applied() {
        let json =
            r#"{"editor.tabSize": 2, "[go]": {"editor.tabSize": 8, "editor.insertSpaces": false}}"#;
        assert_eq!(resolve(json, Some("go")).tab_size, 8);
        assert!(!resolve(json, Some("go")).insert_spaces);
        assert_eq!(resolve(json, Some("json")).tab_size, 2);
    }

    #[test]
    fn enum_spellings_are_parsed() {
        assert_eq!(
            resolve(r#"{"editor.wordWrap": "on"}"#, None).word_wrap,
            WordWrap::On
        );
        assert_eq!(
            resolve(r#"{"editor.wordWrap": "bounded"}"#, None).word_wrap,
            WordWrap::Bounded
        );
        assert_eq!(
            resolve(r#"{"editor.lineNumbers": "relative"}"#, None).line_numbers,
            LineNumbers::Relative
        );
        assert_eq!(
            resolve(r#"{"editor.cursorStyle": "block"}"#, None).cursor_style,
            CursorStyle::Block
        );
        assert_eq!(
            resolve(r#"{"files.eol": "\r\n"}"#, None).eol,
            EolSetting::Crlf
        );
    }

    #[test]
    fn unknown_enum_spellings_fall_back_to_the_default() {
        assert_eq!(
            resolve(r#"{"editor.wordWrap": "sideways"}"#, None).word_wrap,
            WordWrap::Off
        );
        assert_eq!(
            resolve(r#"{"editor.lineNumbers": 42}"#, None).line_numbers,
            LineNumbers::On
        );
    }

    #[test]
    fn out_of_range_numbers_are_clamped() {
        assert_eq!(resolve(r#"{"editor.tabSize": 0}"#, None).tab_size, 1);
        assert_eq!(resolve(r#"{"editor.tabSize": 9999}"#, None).tab_size, 64);
        assert_eq!(resolve(r#"{"editor.fontSize": 0}"#, None).font_size, 4.0);
    }

    #[test]
    fn rulers_are_read_as_a_list() {
        assert_eq!(
            resolve(r#"{"editor.rulers": [80, 120]}"#, None).rulers,
            vec![80, 120]
        );
        assert!(resolve(r#"{"editor.rulers": "nonsense"}"#, None)
            .rulers
            .is_empty());
    }

    #[test]
    fn indent_unit_follows_insert_spaces() {
        assert_eq!(
            resolve(r#"{"editor.tabSize": 2}"#, None).indent_unit(),
            "  "
        );
        assert_eq!(
            resolve(r#"{"editor.insertSpaces": false}"#, None).indent_unit(),
            "\t"
        );
    }

    #[test]
    fn line_height_is_derived_when_unset() {
        assert_eq!(
            resolve(r#"{"editor.fontSize": 14}"#, None).effective_line_height(),
            21.0
        );
        assert_eq!(
            resolve(r#"{"editor.lineHeight": 30}"#, None).effective_line_height(),
            30.0
        );
    }

    #[test]
    fn the_colour_theme_is_not_language_scoped() {
        // A `[rust]` section must not change the workbench theme when a Rust
        // file is focused.
        let s = resolve(
            r#"{"workbench.colorTheme": "Solarized Light", "[rust]": {"workbench.colorTheme": "Monokai"}}"#,
            Some("rust"),
        );
        assert_eq!(s.color_theme, "Solarized Light");
    }
}
