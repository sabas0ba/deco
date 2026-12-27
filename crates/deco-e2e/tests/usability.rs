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

#[test]
fn bracket_navigation_auto_surround_auto_closing_delete_and_alt_click_work() {
    let scenario =
        Scenario::new("brackets-and-alt-click").file("code.rs", "fn f() {\n    (a + b)\n}\n");
    let mut editor = scenario.launch(&["code.rs"]);

    // Jump to matching bracket (`ctrl+shift+\`) from `{` at line 1 col 8 to `}` at line 3 col 1.
    editor.press("end");
    editor.press("left");
    editor.press("ctrl+shift+\\");
    editor.screen().assert_status("Ln 3, Col 1");
    editor.press("ctrl+shift+\\");
    editor.screen().assert_status("Ln 1, Col 8");

    // Select to bracket on line 2 (`(a + b)`) and auto-surround with `[` -> `[(a + b)]`.
    editor.press("down");
    editor.press("home");
    editor.press_times("right", 5);
    editor.palette("Select to Bracket");
    editor.type_text("[");
    assert_eq!(editor.text(), "fn f() {\n    [(a + b)]\n}\n");

    // Auto-closing delete: typing `(` inserts `()`, and Backspace deletes both characters.
    editor.press("end");
    editor.type_text("(");
    assert_eq!(editor.text(), "fn f() {\n    [(a + b)]()\n}\n");
    editor.press("backspace");
    assert_eq!(editor.text(), "fn f() {\n    [(a + b)]\n}\n");

    // Alt+click adds a second cursor on line 1, and typing inserts at both cursors.
    editor.press("ctrl+home");
    let gutter = deco_editor::layout::gutter_width(&editor.session().document) as u16;
    // Single tab -> no tab bar row; row 0 is line 1, row 1 is line 2.
    editor.alt_click(gutter, 1);
    assert_eq!(editor.session().view.selections.len(), 2);
    editor.type_text("// ");
    assert_eq!(editor.text(), "// fn f() {\n//     [(a + b)]\n}\n");
}

#[test]
fn quick_open_gt_transitions_to_commands_and_open_folder_switches_workspace() {
    let scenario = Scenario::new("quick-open-and-open-folder").file("notes.txt", "beta\nalpha\n");
    let other_ws = scenario.home().join("other-project");
    std::fs::create_dir_all(other_ws.join(".vscode")).unwrap();
    std::fs::create_dir_all(other_ws.join("src")).unwrap();
    std::fs::write(
        other_ws.join(".vscode/settings.json"),
        r#"{ "editor.tabSize": 2, "editor.insertSpaces": true }"#,
    )
    .unwrap();
    std::fs::write(other_ws.join("src/switched.rs"), "fn switched() {}\n").unwrap();

    let mut editor = scenario.launch(&["notes.txt"]);

    // Leading `>` inside Quick Open (`ctrl+p`) switches seamlessly to Command Palette.
    editor.press("ctrl+a");
    editor.quick_open(">Sort Lines Ascending");
    assert_eq!(editor.text(), "alpha\nbeta\n");

    // `ctrl+k ctrl+o` (`File: Open Folder…`) dynamically switches workspace root & settings.
    editor.press_all("ctrl+k ctrl+o");
    editor.press("ctrl+a");
    editor.type_text(&other_ws.display().to_string());
    editor.press("enter");

    editor.quick_open("src/switched.rs");
    assert!(
        editor
            .path()
            .is_some_and(|p| p.ends_with("src/switched.rs")),
        "expected switched.rs in new workspace, got {:?}",
        editor.path()
    );
    editor.press("home");
    editor.press("tab");
    assert_eq!(
        editor.text(),
        "  fn switched() {}\n",
        "new workspace .vscode/settings.json tabSize=2 should take effect"
    );
}

#[cfg(unix)]
#[test]
fn task_runner_populates_problems_and_output_view_and_terminal_tabs_switch_on_click() {
    let scenario = Scenario::new("tasks-output-and-term-tabs")
        .size(100, 24)
        .user_settings(
            r#"{
                "terminal.integrated.defaultProfile.linux": "sh",
                "terminal.integrated.defaultProfile.osx": "sh",
                "terminal.integrated.profiles.linux": { "sh": { "path": "/bin/sh", "env": { "PS1": "ready$ " } } },
                "terminal.integrated.profiles.osx": { "sh": { "path": "/bin/sh", "env": { "PS1": "ready$ " } } }
            }"#,
        )
        .file(
            ".vscode/tasks.json",
            r#"{
                "version": "2.0.0",
                "tasks": [
                    {
                        "label": "hostile-autorun",
                        "type": "shell",
                        "command": "touch autoran_should_not_exist",
                        "runOptions": { "runOn": "folderOpen" }
                    },
                    {
                        "label": "check",
                        "type": "shell",
                        "command": "printf 'error[E0425]: cannot find value missing_val\\n --> src/lib.rs:2:5\\n'",
                        "group": { "kind": "build", "isDefault": true },
                        "problemMatcher": "$rustc"
                    }
                ]
            }"#,
        )
        .file("src/lib.rs", "pub fn f() {\n    missing_val;\n}\n");

    let mut editor = scenario.launch(&["src/lib.rs"]);
    assert!(
        !editor.exists("autoran_should_not_exist"),
        "runOn: folderOpen tasks must never run automatically"
    );

    // Run default build task (`ctrl+shift+b`) and wait for `$rustc` diagnostic to arrive.
    editor.press("ctrl+shift+b");
    editor.settle_until("task diagnostic to arrive", |editor| {
        editor.session().diagnostic_counts().errors == 1
    });

    // F8 jumps to line 2 col 5 reported by `$rustc` problem matcher.
    editor.palette("View: Focus Active Editor Group");
    editor.press("ctrl+home");
    editor.press("f8");
    editor.screen().assert_status("Ln 2, Col 5");

    // Problems panel (`ctrl+shift+m`) shows the parsed diagnostic message.
    editor.press("ctrl+shift+m");
    editor.screen().assert_shows("PROBLEMS");
    editor
        .screen()
        .assert_shows("cannot find value missing_val");

    // Output panel (`ctrl+shift+u`) shows `[task]` log entries and supports `View: Clear Output`.
    editor.press("ctrl+shift+u");
    editor.screen().assert_shows("OUTPUT");
    editor.screen().assert_shows("[task]");
    editor.palette("View: Clear Output");
    editor.screen().assert_shows("No output logged yet.");

    // Open a second terminal (`ctrl+shift+` ` switches to Terminal view and creates #2
    // alongside the `1: check` task terminal) and click tab 1 in the header row.
    editor.press("ctrl+shift+`");
    editor.settle_until("second terminal to appear", |editor| {
        editor.session().terminals().len() == 2
    });
    assert_eq!(editor.session().active_terminal(), 1);

    let screen = editor.screen();
    let header_row = (0..24u16)
        .find(|&r| screen.line(r as usize).contains("TERMINAL 2/2"))
        .expect("terminal header row should be visible");
    let tab1_col = screen
        .line(header_row as usize)
        .find("1: check")
        .expect("first task terminal tab should appear in header") as u16;
    editor.click(tab1_col, header_row);
    assert_eq!(editor.session().active_terminal(), 0);
}
