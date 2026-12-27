# 設定とテーマ

`deco` は VS Code の設定ファイル形式と設定キー・コマンド識別子をそのまま使用します。

## 設定ファイルの読み込み先と編集方法

`deco` 専用の設定ディレクトリを最優先で読み込み、該当ファイルが存在しない場合は VS Code の設定ディレクトリを読み取り専用フォールバックとして参照します。

| OS | deco 設定ディレクトリ | VS Code フォールバック先（読み取り専用） |
| --- | --- | --- |
| Linux / BSD | `$XDG_CONFIG_HOME/deco`（未設定時 `~/.config/deco`） | `~/.config/Code/User`（拡張機能は `~/.vscode/extensions`） |
| macOS | `~/Library/Application Support/deco` | `~/Library/Application Support/Code/User` |
| Windows | `%APPDATA%\deco` | `%APPDATA%\Code\User` |

`deco` のディレクトリ配下には `settings.json`、`keybindings.json`、`permissions.json`、`extensions/`、[`snippets/`](snippets.md#your-own-snippets) が格納されます。**VS Code 側のディレクトリへ書き込むことは一切ありません。**

また、`deco` がバックグラウンドで設定ファイルを自動変更することもありません。`ctrl+,` (`workbench.action.openSettings`) で `deco` の `settings.json` を、`ctrl+k ctrl+s` (`workbench.action.openGlobalKeybindings`) で `keybindings.json` をエディタタブとして開けます。編集後に明示的に `ctrl+s` で保存すると、開いているすべてのタブの設定・カラー theme・キーバインドが再起動なしで即座に再読み込みされます。

## `settings.json` とスコープ階層

JSONC（行コメント・ブロックコメント・末尾カンマ）に対応し、VS Code と同じ優先順位で上書き解決されます。

```text
Default  <  User  <  Remote  <  Workspace  <  Folder
```

`Remote` スコープはリモート接続時のみ接続先マシンの `machine-settings.json` から読み込まれ、信頼境界外として扱われます（[リモートマシン固有の設定](remote.md#settings-that-belong-to-the-machine)参照）。

言語別の上書きセクション (`[rust]`, `[makefile]` 等) も開いているドキュメントの言語に応じて適用されます。

```jsonc
{
  "editor.tabSize": 4,
  "editor.insertSpaces": true,
  "files.trimTrailingWhitespace": true,
  "files.insertFinalNewline": true,

  "[nix]": {
    "editor.tabSize": 2
  },
  "[makefile]": {
    "editor.insertSpaces": false
  }
}
```

主な対応設定キーは以下のとおりです。

- **編集・インデント・保存**: `editor.tabSize`, `editor.insertSpaces`, `editor.detectIndentation`, `editor.wordSeparators`, `editor.wordWrap`, `editor.wordWrapColumn`, `editor.wrappingIndent`, `editor.autoClosingBrackets`, `editor.autoIndent`, `editor.trimAutoWhitespace`, `editor.tabCompletion`, `files.eol`, `files.trimTrailingWhitespace`, `files.insertFinalNewline`, `files.encoding`, `files.autoSave`, `files.autoSaveDelay`, `files.exclude`
- **表示・フォント・UI**: `workbench.colorTheme`, `workbench.sideBar.location`, `workbench.editor.enablePreview`, `editor.lineNumbers`, `editor.renderWhitespace`, `editor.renderControlCharacters`, `editor.unicodeHighlight.invisibleCharacters`, `editor.cursorStyle`, `editor.cursorSurroundingLines`, `editor.scrollBeyondLastLine`, `editor.rulers`, `editor.semanticHighlighting.enabled`, `editor.fontFamily`, `editor.fontSize`, `editor.lineHeight`（フォント系 3 項目は GPU フロントエンド専用）
- **Git・ターミナル・クリップボード・マウス**: `git.enabled`, `git.path`, `git.decorations.enabled`, `terminal.integrated.defaultProfile.*`, `terminal.integrated.profiles.*`, `terminal.integrated.scrollback`, `terminal.integrated.drawBoldTextInBrightColors`, `deco.clipboard.osc52`, `deco.mouse`
- **LSP・拡張機能・AI 制御**: `deco.lsp.enabled`, `deco.lsp.servers`, `deco.extensions.sandbox`, `deco.extensions.containerRuntime`, `deco.extensions.containerImage`, `extensions.permissions.default`, `extensions.host.enabled`, `extensions.host.startupTimeoutMs`, `extensions.host.maxOldSpaceSizeMb`, `chat.disableAIFeatures`

`files.eol` は新規ファイルおよび改行を含まないバッファの初期改行コードを指定します。既存のファイルが持つ LF / CRLF はそのまま維持され、`workbench.action.editor.changeEOL` コマンドで明示的に変換できます。

### Workspace 設定やリモート設定から変更できないセキュリティ項目

<a id="settings-a-workspace-cannot-set"></a>

実行コードの権限や隔離境界を制御する以下の設定は、`Default` とユーザー自身の `User` 設定からのみ読み込まれます。クローンしたリポジトリの `.vscode/settings.json` やリモートの `machine-settings.json` に記述されていても無視され、警告リストに記録されます。

| 設定キー | 既定値 | 役割 |
| --- | --- | --- |
| `deco.extensions.sandbox` | `"container"` | `"container"`（コンテナ隔離）または `"process"`（ローカル Node 子プロセス） |
| `deco.extensions.containerRuntime` | `podman` → `docker` の順で検索 | `"podman"`、`"docker"`、またはその絶対パスのみ許可 |
| `deco.extensions.containerImage` | digest 固定 Node 22 イメージ | `name@sha256:<64 hex>` 形式の digest 固定指定のみ許可 |
| `extensions.host.enabled` | `true` | `false` で拡張機能ホストの起動を全面無効化 |
| `extensions.host.startupTimeoutMs` | `10000` | ホスト起動の待機タイムアウト（100〜300,000 ms にクランプ） |
| `extensions.host.maxOldSpaceSizeMb` | `256` | Node V8 ヒープ上限およびコンテナメモリ上限（32〜16,384 MiB にクランプ） |
| `chat.disableAIFeatures` | `false` | `true` で AI 宣言を持つ拡張機能のコマンド表示と起動を遮断 |
| `deco.lsp.servers` / `terminal.integrated.profiles.*` | 組み込み既定 | 起動する LSP サーバおよびシェル実行ファイルの定義 |

### インデント自動検出 (`editor.detectIndentation`)

`editor.detectIndentation`（既定 `true`）が有効な場合、ファイル先頭最大 10,000 行を走査してタブ文字とスペースの比率および連続行間のインデント差分幅からインデント設定を自動判定します。設定値と異なるインデントが検出・適用された場合は status bar に `Spaces: 2 (detected)` のように表示されます。常に設定値を強制したい場合は `"editor.detectIndentation": false` を設定します。

![2 スペースと 4 スペースのファイルでのインデント自動検出](img/detect-indentation.svg)

### 表示設定

![既定表示、空白可視化、ルーラー、10 行間隔行番号の比較](img/view-settings.svg)

| 設定キー | 指定可能な値 | 動作 |
| --- | --- | --- |
| `editor.renderWhitespace` | `none`, `selection` (既定), `boundary`, `trailing`, `all` | スペースを `·`、タブを `→` で描画 |
| `editor.rulers` | 列番号の配列（例: `[80, 100]`） | 指定列の背景を `editorRuler.foreground` で薄く着色 |
| `editor.lineNumbers` | `on` (既定), `off`, `relative`, `interval` | 行番号表示（`interval` は 10 行ごと＋現在行） |
| `editor.cursorStyle` | `line` (既定), `block`, `underline`, `-thin`, `-outline` | TUI では `DECSCUSR` シーケンス（明示設定時のみ送出）、GUI ではキャレット矩形形状に反映 |

### 文字エンコーディング

<a id="file-encodings"></a>
<a id="文字エンコーディング"></a>

`files.encoding`（既定 `utf8`）は以下のエンコーディングに対応しています（外部 crate を使わず [WHATWG Encoding Standard](https://encoding.spec.whatwg.org/) の変換表を `deco-encoding` に内蔵しています）。

| 設定値 | エンコーディング |
| --- | --- |
| `utf8` / `utf8bom` | UTF-8（BOM なし / BOM 付き） |
| `utf16le` / `utf16be` | UTF-16（BOM 付き） |
| `windows1252` / `iso88591` | 西欧 (Windows-1252 / ISO-8859-1) |
| `shiftjis` / `eucjp` | 日本語 (Shift_JIS［Windows-31J］ / EUC-JP) |

ファイル先頭に BOM がある場合は設定値より優先されます。`UTF-8` 以外のファイルは status bar にエンコーディング名が表示されます。**変換不能なバイト列を `U+FFFD` 等で黙って破壊することはありません。** 不正なバイト列を含むファイルのオープンや、対象エンコーディングで表現できない文字（Shift_JIS における `é` やバックスラッシュへ縮退する `U+00A5` 等）を含む保存は書き込みを行わずにエラー位置を報告します。

コマンドパレットの **Change File Encoding** (`workbench.action.editor.changeEncoding`) から、指定エンコーディングでの再読み込み (**Reopen with Encoding**) および別エンコーディングでの保存 (**Save with Encoding**) を実行できます（ローカルセッションのみ対応）。

### 自動保存 (`files.autoSave`)

`files.autoSave: "afterDelay"` を設定すると、最後の編集から `files.autoSaveDelay` ミリ秒（最小 100 ms）入力が途切れたアイドル時に自動保存します（既定は `"off"`）。`onFocusChange` と `onWindowChange` は非対応であり、設定時は警告リストに記録されます。

## `keybindings.json`

chord（2 段階キー）、`when` 条件式、macOS 専用 `mac` キー、`-command` による既定バインド解除に対応しています。後半のルールほど優先されます。構文エラーがあるエントリは問題リストに記録してスキップし、エディタの起動自体は妨げません。

```jsonc
[
  { "key": "ctrl+alt+n", "command": "editor.action.insertLineAfter",
    "when": "editorTextFocus && !editorReadonly" },
  { "key": "ctrl+k ctrl+d", "command": "-editor.action.moveSelectionToNextFindMatch" }
]
```

## カラー theme

<a id="colour-themes"></a>

`Default Dark Modern` と `Default Light Modern` の 2 テーマを内蔵するほか、`deco` および VS Code の拡張機能ディレクトリにインストールされたすべてのテーマ拡張 (`contributes.themes`) をホストプロセス不要で読み込みます（`colors`、`tokenColors`、`semanticTokenColors`、`include` 連鎖に対応。古い plist 形式の `.tmTheme` と `-` スコープ除外は非対応）。

![ダークテーマからライトテーマへの切り替え](img/color-theme.svg)

`ctrl+k ctrl+t` (`workbench.action.selectTheme`) でセッション中のテーマを即座に切り替えられます。次回起動以降も維持する場合は、`ctrl+,` で `settings.json` を開いて `"workbench.colorTheme"` を記述し `ctrl+s` で保存してください。
