//! End-to-end scenarios for workspace CLI, file:line navigation, live
//! configuration reload, snippet tab completion, AI extension gating, Zen Mode,
//! editing utilities, and mouse enhancements.

use deco_e2e::Scenario;

#[test]
fn workspace_flag_opens_project_without_positional_files() {
    let scenario = Scenario::new("workspace-flag")
        .workspace_settings(r#"{ "editor.tabSize": 2, "editor.insertSpaces": true }"#)
        .file("src/main.rs", "fn main() {\n  greet();\n}\n")
        .file("src/lib.rs", "pub fn greet() {}\n");

    let mut editor = scenario.launch(&["--workspace", "."]);

    // Workspace settings apply even with zero positional files.
    editor.press("tab");
    assert_eq!(editor.text(), "  ");
    editor.press_times("backspace", 2);

    // Quick Open lists the workspace files and supports `file:line:column`.
    editor.quick_open("src/main.rs:2:3");
    assert!(
        editor.path().is_some_and(|p| p.ends_with("main.rs")),
        "expected main.rs, got {:?}",
        editor.path()
    );
    editor.screen().assert_status("Ln 2, Col 3");

    // `:line` inside Quick Open jumps within the active file.
    editor.quick_open(":3:1");
    editor.screen().assert_status("Ln 3, Col 1");
}

#[test]
fn goto_flag_opens_files_at_line_and_column() {
    let scenario = Scenario::new("cli-goto")
        .file("src/a.rs", "one\ntwo\nthree\nfour\n")
        .file("src/b.rs", "alpha\nbeta\ngamma\n");

    let mut editor = scenario.launch(&["-g", "src/a.rs:3:2", "src/b.rs:2:4"]);
    assert!(editor.path().is_some_and(|p| p.ends_with("a.rs")));
    editor.screen().assert_status("Ln 3, Col 2");

    editor.press("ctrl+tab");
    assert!(editor.path().is_some_and(|p| p.ends_with("b.rs")));
    editor.screen().assert_status("Ln 2, Col 4");
}

#[test]
fn opening_and_saving_user_settings_reloads_configuration_live() {
    let scenario = Scenario::new("live-settings").file("a.txt", "x\n");
    let mut editor = scenario.launch(&["a.txt"]);

    // Open user settings (`ctrl+,`), edit tabSize to 2, and save (`ctrl+s`).
    editor.press("ctrl+,");
    assert!(
        editor
            .path()
            .is_some_and(|p| p.ends_with("deco/settings.json")),
        "expected settings.json, got {:?}",
        editor.path()
    );
    editor.press("ctrl+a");
    editor.type_text("{\n  \"editor.tabSize\": 2,\n  \"editor.insertSpaces\": true\n}\n");
    editor.press("ctrl+s");
    editor.screen().assert_status("reloaded settings");

    // Switch back to `a.txt` and verify the new tabSize applies immediately.
    editor.press("ctrl+tab");
    assert!(editor.path().is_some_and(|p| p.ends_with("a.txt")));
    editor.press("tab");
    assert_eq!(editor.text(), "  x\n");
}

#[test]
fn opening_and_saving_keybindings_reloads_keymap_live() {
    let scenario = Scenario::new("live-keybindings").file("a.txt", "hello\n");
    let mut editor = scenario.launch(&["a.txt"]);

    editor.press_all("ctrl+k ctrl+s");
    assert!(
        editor
            .path()
            .is_some_and(|p| p.ends_with("deco/keybindings.json")),
        "expected keybindings.json, got {:?}",
        editor.path()
    );
    editor.press("ctrl+a");
    editor.type_text(
        "[{\"key\": \"ctrl+alt+u\", \"command\": \"editor.action.transformToUppercase\"}]\n",
    );
    editor.press("ctrl+s");
    editor.screen().assert_status("reloaded keybindings");

    editor.press("ctrl+tab");
    editor.press("ctrl+a");
    editor.press("ctrl+alt+u");
    assert_eq!(editor.text(), "HELLO\n");
}

#[test]
fn trim_trailing_whitespace_on_save_and_editing_commands_work() {
    let scenario = Scenario::new("trim-and-transforms")
        .user_settings(
            r#"{
                "files.trimTrailingWhitespace": true,
                "files.insertFinalNewline": true
            }"#,
        )
        .file("notes.txt", "charlie   \nalpha\t\nbeta  \n");
    let mut editor = scenario.launch(&["notes.txt"]);

    // Sort lines ascending via command palette, then save.
    editor.press("ctrl+a");
    editor.palette("Sort Lines Ascending");
    editor.press("ctrl+s");

    assert_eq!(editor.on_disk("notes.txt"), "alpha\nbeta\ncharlie\n");

    // Switch line ending sequence to CRLF via command palette and check status bar.
    editor.palette("Change End of Line Sequence");
    editor.type_text("CRLF");
    editor.press("enter");
    editor.screen().assert_status("CRLF");
    editor.press("ctrl+s");
    assert_eq!(editor.on_disk("notes.txt"), "alpha\r\nbeta\r\ncharlie\r\n");
}

#[test]
fn tab_completion_expands_workspace_snippets() {
    let scenario = Scenario::new("tab-completion")
        .user_settings(r#"{ "editor.tabCompletion": "on" }"#)
        .file(
            ".vscode/rust.code-snippets",
            r#"{
                "Main function": {
                    "prefix": "mfn",
                    "body": ["fn ${1:main}() {", "    $0", "}"],
                    "scope": "rust"
                }
            }"#,
        )
        .file("src/lib.rs", "");
    let mut editor = scenario.launch(&["src/lib.rs"]);

    editor.type_text("mfn");
    editor.press("tab");
    assert_eq!(editor.text(), "fn main() {\n    \n}");
    // Typing replaces placeholder $1 ("main"), and Tab advances to $0.
    editor.type_text("run");
    editor.press("tab");
    editor.type_text("ok();");
    assert_eq!(editor.text(), "fn run() {\n    ok();\n}");
}

#[test]
fn disable_ai_features_hides_ai_extensions_and_print_config_reports_it() {
    let scenario = Scenario::new("disable-ai")
        .user_settings(
            r#"{
                "chat.disableAIFeatures": true,
                "extensions.host.enabled": false
            }"#,
        )
        .file("a.txt", "hello\n");

    // Install one AI extension and one ordinary extension.
    let ext_root = scenario.home().join(".config/deco/extensions");
    let ai_dir = ext_root.join("acme.ai-helper-1.0.0");
    std::fs::create_dir_all(&ai_dir).unwrap();
    std::fs::write(
        ai_dir.join("package.json"),
        r#"{
            "name": "ai-helper",
            "version": "1.0.0",
            "main": "./ext.js",
            "contributes": {
                "commands": [{ "command": "acme.askAi", "title": "Acme: Ask AI" }],
                "chatParticipants": [{ "id": "acme.chat", "name": "acme" }]
            }
        }"#,
    )
    .unwrap();

    let plain_dir = ext_root.join("acme.plain-1.0.0");
    std::fs::create_dir_all(&plain_dir).unwrap();
    std::fs::write(
        plain_dir.join("package.json"),
        r#"{
            "name": "plain-helper",
            "version": "1.0.0",
            "main": "./ext.js",
            "contributes": {
                "commands": [{ "command": "acme.plainTask", "title": "Acme: Plain Task" }]
            }
        }"#,
    )
    .unwrap();

    let report = scenario.print_config(&["a.txt"]);
    assert!(report.contains("ai features         disabled"), "{report}");
    assert!(
        report.contains("disabled (extensions.host.enabled is false)"),
        "{report}"
    );

    let mut editor = scenario.launch(&["a.txt"]);
    editor.press("ctrl+shift+p");
    editor.type_text("Acme:");
    let screen = editor.screen();
    screen.assert_shows("Acme: Plain Task");
    screen.assert_lacks("Acme: Ask AI");
}

#[test]
fn zen_mode_middle_click_tab_close_and_prompt_wheel_scroll_work() {
    let scenario = Scenario::new("zen-and-mouse")
        .file("one.txt", "first\n")
        .file("two.txt", "second\n")
        .file("three.txt", "third\n");
    let mut editor = scenario.launch(&["one.txt", "two.txt", "three.txt"]);

    // Open side bar, enter Zen Mode (hides side bar), exit Zen Mode (restores side bar).
    editor.press("ctrl+b");
    editor.screen().assert_shows("EXPLORER");
    editor.press_all("ctrl+k z");
    editor.screen().assert_lacks("EXPLORER");
    editor.press_all("ctrl+k z");
    editor.screen().assert_shows("EXPLORER");
    editor.press("ctrl+b");

    // Middle-click the first tab (" one.txt ") on row 0, col 2 to close it.
    assert_eq!(editor.session().tab_count(), 3);
    editor.middle_click(2, 0);
    assert_eq!(editor.session().tab_count(), 2);

    // Open command palette and scroll down with the mouse wheel over row 2.
    editor.press("ctrl+shift+p");
    let before = editor.screen().line(2).to_owned();
    editor.wheel(10, 2, 3);
    let after = editor.screen().line(2).to_owned();
    assert_ne!(before, after, "wheel over prompt list should scroll rows");
}
