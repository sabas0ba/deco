# Changelog

リリースごとの主な変更履歴を新しい順に記載します。各バージョン見出し配下の本文は `cargo xtask release-notes` によって GitHub Releases のノートとしてそのまま出力されます。

## Unreleased

### CLI・ワークスペース・開発環境

- ローカル編集でも `--workspace <DIR>` をサポートし、ファイル引数を指定せずにプロジェクトルートを開いて Quick Open、Explorer、全文検索、`.vscode/settings.json` 読み込みを利用可能にした。
- `workbench.action.files.openFolder` (`ctrl+k ctrl+o`) を実装し、起動後の動的 workspace 切り替え（`.deco/settings.json` / `.vscode/settings.json` と workspace スニペットの再読込、Explorer・Quick Open・全文検索・拡張機能ホスト・LSP・Git の再初期化）に対応した。
- `.deco/tasks.json` / `.vscode/tasks.json` を読み込むタスクランナー (`workbench.action.tasks.build` / `ctrl+shift+b`, `workbench.action.tasks.test`, `workbench.action.tasks.runTask`) を実装し、統合ターミナルでのタスク実行および標準 problem matcher (`$rustc`, `$tsc`, `$gcc`, `$go`) による診断・Problems ビュー連携に対応した（`runOptions.runOn: "folderOpen"` の自動実行はセキュリティ上抑止）。
- `-g` / `--goto` オプションおよび `file:line[:column]` 形式のファイル引数をサポートし、指定行・列にカーソルを移動した状態で開けるようにした。
- Quick Open (`ctrl+p`) で `file:line[:column]` 指定、アクティブファイル内の `:line[:column]` ジャンプ、先頭 `>` 入力によるコマンドパレットへの遷移、および先頭 `@` 入力によるドキュメントシンボル一覧への遷移に対応した。
- Nix 環境向けの開発環境定義 `shell.nix` を追加した。

### 設定・キーバインド・表示

- `workbench.action.openSettings` (`ctrl+,`) および `workbench.action.openGlobalKeybindings` (`ctrl+k ctrl+s`) を実装し、ユーザー設定ファイルのオープンと保存時 (`ctrl+s`) の即時ホットリロードに対応した。
- Zen Mode (`ctrl+k z`, `workbench.action.toggleZenMode`, `inZenMode` コンテキストキー) と、GPU フロントエンド向けのズーム操作 (`ctrl+=`, `ctrl+-`, `ctrl+0`, `workbench.action.zoomIn` / `zoomOut` / `zoomReset`) を実装した。
- panel 内に Output ビュー (`workbench.action.output.toggleOutput` / `ctrl+shift+u`, `workbench.output.action.clearOutput`, `outputFocus` コンテキストキー) を追加し、設定・LSP・Git・拡張機能・workspace・タスクの稼働ログ閲覧に対応した。
- 複数の統合ターミナル起動時に panel ヘッダへタブ一覧を描画し、左クリックによる切り替えおよび中クリックによる終了に対応した。
- `files.trimTrailingWhitespace` による保存時の末尾空白自動削除と、`workbench.action.editor.changeEOL` による改行コード (LF / CRLF) 切替および CRLF 表示を追加した。
- `editor.tabCompletion` (`"on"`, `"onlySnippets"`, `"off"`) による `Tab` キーでのユーザースニペット展開に対応した。

### 編集・タブ・マウス・Git・拡張機能・言語対応

- 対応括弧へのジャンプ (`editor.action.jumpToBracket` / `ctrl+shift+\`)、括弧範囲の選択 (`editor.action.selectToBracket`)、選択範囲の括弧・引用符囲み (`editor.autoSurround`)、自動補完された空括弧・引用符対の Backspace 同時削除 (`editor.autoClosingDelete`)、および `alt+click` によるマルチカーソルの追加・解除を実装した。
- LSP の `textDocument/prepareRename`（改名可否の事前検証と対象範囲・初期名の取得）および `textDocument/documentHighlight`（同一ファイル内の同一シンボル出現箇所ハイライト）に対応した。
- 行結合 (`joinLines`)、行ソート (`sortLinesAscending` / `sortLinesDescending`)、大文字・小文字変換 (`transformToUppercase` / `transformToLowercase`)、選択複製 (`duplicateSelection`)、インデント変換 (`indentationToSpaces` / `indentationToTabs`)、末尾空白削除 (`trimTrailingWhitespace`) を追加した。
- タブ一括クローズ (`closeOtherEditors`, `closeSavedEditors`, `closeAllEditors`)、パスコピー (`copyFilePath`, `copyRelativeFilePath`)、中クリックによるタブクローズを追加した。
- コマンドパレット・Quick Open 等の prompt リスト、Source Control ビュー、Problems ビューでのマウスホイールスクロールに対応した。
- Git 連携に `git.unstageAll` と、実行直前の `git status` 再検証および確認入力を伴う `git.cleanAll` (全未ステージ変更の破棄) を追加した。
- `chat.disableAIFeatures` による AI 拡張機能のコマンド非表示・起動拒否、ならびに `extensions.host.enabled`、`extensions.host.startupTimeoutMs`、`extensions.host.maxOldSpaceSizeMb` の適用を実装した。
- シンタックスハイライトに Nix、C#、Scala、Zig を追加し、組み込み LSP 定義に `clangd`、`nil`、`zls` を追加した。
- 全ドキュメントを技術文書調の日本語に刷新した。

## 0.1.0

初回リリース。VS Code の `settings.json`、`keybindings.json`、カラー theme を互換の優先順位で読み込み、ターミナル (TUI) または GPU ウィンドウ (GUI) 上で動作するテキストエディタ、および capability broker により権限を制限した Node 製拡張機能ホストを実装しました。

開発初期段階のリリースであり、設定互換レイヤ・基本編集・LSP・リモート接続・拡張機能サンドボックスの基盤を対象としています。機能ごとの対応範囲と制約は `README.md` および `docs/` の各ページに記載しています。

### 設定互換レイヤ

- VS Code と同一の配置場所および優先順位 (`Default < User < Remote < Workspace < Folder`) で JSONC 形式の `settings.json` と `keybindings.json` を読み込む。
- インストール済み拡張機能内のテーマを含む VS Code カラー theme ファイルを読み込む。
- `deco --print-config` により解決後の設定値と設定上の問題箇所を一覧出力する。

### 編集機能

- rope ベースのテキストバッファ、マルチカーソル、行・ブロックコメント、折り返し、undo/redo、タブと画面分割、ファイル内検索・置換、Quick Open、行・シンボル移動、workspace 横断検索を実装した。

### Language Server (LSP)

- ユーザー設定で許可されたサーバに対し、診断、hover、定義移動、参照検索、ドキュメントシンボル、補完、semantic tokens、整形を実装した。

### 拡張機能

- capability broker 配下で動作する Node 拡張機能ホストと `vscode` API shim を実装した。マニフェストの capability 宣言を上限として扱い、未許可の操作は空値で代替せず明示的に拒否する。許可判断は拡張機能のバージョン単位で保存され、コマンドパレットから取り消し可能とした。

### リモート開発

- `--remote ssh-remote+host`、`wsl+Distro`、`dev-container+id` によるリモートファイルの閲覧・編集・保存、全文検索、ポート転送、リモート側での LSP 実行および拡張機能ファイルアクセスを実装した。`--remote-install` 指定時のみリモート環境へバイナリを配置する。

### 0.1.0 時点の制限事項

- 拡張機能 API の対応範囲はコマンド登録、メッセージ表示、`workspace.fs`、`workspace.applyEdit` に限定され、エディタ状態参照、Quick Pick、Tree View、Webview、Debug Adapter、ならびに `process`・`network`・`env`・`secrets`・`openExternal` は未接続のため拒否される。
- 拡張機能ホストは常にローカルマシン上で動作する。
