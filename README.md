<img src="docs/assets/deco-mark.svg" alt="" width="84" align="right">

# deco

VS Code の設定、keybindings、カラー theme と互換性を持つ Rust 製テキストエディタです。

`deco` は VS Code の `settings.json`、`keybindings.json`、カラー theme 形式をそのまま読み込み、対応する設定項目・コマンド・コンテキストキーに VS Code と同一の識別子を使用します。ターミナル (TUI) と GPU 描画ウィンドウ (GUI) の両フロントエンドを備えます。JavaScript コードを持つ拡張機能は既定でコンテナ隔離された別プロセスの Node ホスト上で実行され、ファイル操作はすべて `deco` の capability broker による権限検査を経由します。

**ステータス: 開発初期段階。** テキスト編集および下記互換レイヤは実装・テスト済みです。未実装機能と制約については[未実装機能と現在の制約](#未実装機能と現在の制約)および [Roadmap](docs/roadmap.md) を参照してください。

```console
$ deco src/main.rs                    # ターミナル (TUI) でファイルを開く
$ deco -g src/main.rs:42:5            # 指定した行・列にカーソルを置いて開く
$ deco --workspace ~/repos/my-app     # workspace ルートを指定して起動する
$ deco src/main.rs --frontend gui     # GPU ウィンドウで開く (--features gui ビルド時)
$ deco --print-config                 # 解決済みの設定値と警告を表示する
```

## インストール

### リリース済みバイナリ

[Releases ページ](https://github.com/sabas0ba/deco/releases/latest)にて、プラットフォーム別のアーカイブと全アーカイブのハッシュ値を記載した `SHA256SUMS` を配布しています。

| プラットフォーム | アーカイブ |
| --- | --- |
| Linux x86-64 | `deco-x86_64-unknown-linux-gnu.tar.gz` |
| Linux x86-64 (static) | `deco-x86_64-unknown-linux-musl.tar.gz` |
| Linux ARM64 | `deco-aarch64-unknown-linux-gnu.tar.gz` |
| macOS Apple silicon | `deco-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `deco-x86_64-apple-darwin.tar.gz` |
| Windows x86-64 | `deco-x86_64-pc-windows-msvc.zip` |
| Windows ARM64 | `deco-aarch64-pc-windows-msvc.zip` |

アーカイブと `SHA256SUMS` を取得し、実行前に必ずチェックサムを検証してから `PATH` 配下に配置してください（外部シェルスクリプトによるインストーラは提供していません）。

```console
$ curl -fsSLO https://github.com/sabas0ba/deco/releases/latest/download/deco-x86_64-unknown-linux-gnu.tar.gz
$ curl -fsSLO https://github.com/sabas0ba/deco/releases/latest/download/SHA256SUMS
$ sha256sum --ignore-missing -c SHA256SUMS
$ tar xzf deco-x86_64-unknown-linux-gnu.tar.gz
$ install -Dm755 deco-x86_64-unknown-linux-gnu/deco ~/.local/bin/deco
```

macOS では `shasum -a 256 -c SHA256SUMS`、Windows では `Get-FileHash deco-x86_64-pc-windows-msvc.zip` で検証できます。macOS バイナリは公証 (notarization) を行っていないため、ハッシュ検証後に `xattr -d com.apple.quarantine deco` を実行してください。

コード拡張機能を実行する場合は、展開ディレクトリ内の `extension-host/` をバイナリと同じディレクトリ（または `../share/deco/`）に保持するか、環境変数 `DECO_HOST_BOOTSTRAP` で `extension-host/src/bootstrap.js` のパスを指定してください。テキスト編集、テーマ、LSP、Git、リモート接続は `deco` 単体バイナリのみで動作します。

### Cargo によるインストール

```console
$ cargo install --locked --git https://github.com/sabas0ba/deco --tag v0.1.0 deco
```

既定では TUI フロントエンドのバイナリのみをインストールします。GPU フロントエンドを含める場合は `--features gui` を追加してください（111 crate が追加されビルド時間が増加します）。コード拡張機能を使う場合はリポジトリまたはリリースアーカイブ内の `extension-host/src/bootstrap.js` を `DECO_HOST_BOOTSTRAP` に指定してください。

### ソースコードからの起動と開発環境

Rust 1.85 以降（拡張機能ホストのテストには Node 22.13 以降）を使用します。標準の `cargo` 環境と Nix 環境の双方に対応しています。

```console
$ git clone https://github.com/sabas0ba/deco && cd deco
$ cargo run -p deco -- src/main.rs
```

Nix を使用する場合はリポジトリ直下の `shell.nix` から Rust ツールチェーン、Node 22、および Linux GUI ライブラリを含む再現可能な開発シェルを起動できます。

```console
$ nix-shell --run "cargo run -p deco -- src/main.rs"
$ nix-shell --run "cargo xtask ci"
```

## ドキュメント

[`docs/`](docs/README.md) に各機能の仕様と SVG アニメーションを収録しており、[sabas0ba.github.io/deco](https://sabas0ba.github.io/deco/) で公開しています。

| ページ | 内容 |
| --- | --- |
| [テキスト編集](docs/editing.md) | カーソル移動、括弧ジャンプ・自動囲み、行・ブロックコメント、自動インデント、マルチカーソル、折り返し、テキスト変換、undo |
| [タブと分割](docs/tabs.md) | 複数ドキュメント管理、preview、一括保存・クローズ、外部変更検知、画面分割 |
| [画面領域 (Chrome)](docs/chrome.md) | side bar・panel (Terminal / Problems / Output)・Zen Mode (`ctrl+k z`) のレイアウト計算とフォーカス制御 |
| [統合ターミナル](docs/terminal.md) | `` ctrl+` ``、複数タブ切替、タスクランナー (`tasks.json`)、プロファイル設定、VT パーサと疑似端末 |
| [ファイルツリー](docs/files.md) | workspace の遅延走査、動的 workspace 切替 (`ctrl+k ctrl+o`)、ファイル作成・改名・削除、ツリー専用 undo |
| [Git 連携](docs/git.md) | status bar 表示、gutter 差分記号、side-by-side diff、stage・unstage・discard・commit・branch 切替 |
| [シンタックスハイライト](docs/highlighting.md) | TextMate scope 互換 lexer、対応 23 言語、言語モード切替 |
| [検索と置換](docs/find-and-replace.md) | `ctrl+f`、`ctrl+h`、`F3`、正規表現、workspace 横断一括置換 (`ctrl+shift+h`) |
| [コマンドとナビゲーション](docs/commands.md) | コマンドパレット、Quick Open (`>` / `@` / `file:line:col` 対応)、フォルダ切替、タスク実行、全文検索、行移動 |
| [Language Server (LSP)](docs/language-servers.md) | 診断、hover、定義・参照移動、補完、シンボル、出現箇所強調、semantic tokens、整形、prepareRename・rename、code action |
| [スニペット](docs/snippets.md) | プレースホルダ、変数、正規表現変換、ユーザースニペット、Tab 補完 |
| [マウス操作](docs/mouse.md) | `alt+click` マルチカーソル、テキスト・タブ・ツリー・panel・ターミナルタブ・prompt でのクリック、中クリック、ドラッグ、ホイール操作 |
| [設定とテーマ](docs/configuration.md) | `settings.json`、`keybindings.json`、文字エンコーディング、テーマ、設定ホットリロード |
| [拡張機能とサンドボックス](docs/extensions.md) | 4 層隔離、capability broker、権限管理、`chat.disableAIFeatures` |
| [リモート開発](docs/remote.md) | SSH・コンテナ・WSL 接続、リモートサーバの境界制限、ポート転送 |
| [テスト構成](docs/testing.md) | 単体テスト、E2E シナリオ、コンテナ内 GPU フロントエンド検証 |
| [ロードマップ](docs/roadmap.md) | 未実装機能、前提条件、複数 workspace 切替などの計画 |

アニメーションは `cargo xtask docs` により `deco` のレンダラから直接生成され、CI 上の `cargo xtask docs --check` でコードとの一致が検査されます。

![ctrl+d によるマルチカーソル編集](docs/img/multi-cursor.svg)

## 設計方針

**ネイティブ実装とウィンドウ境界に比例する計算量。** テキストバッファには rope を採用し、TUI ビルドの外部依存を 52 crate、拡張機能ホストの npm 依存を 0 パッケージに抑えています（[依存関係](#依存関係)参照）。120×40 ウィンドウ・リリースビルドでの実測値は以下のとおりです。

| 操作 | 1,000 行 | 200,000 行 (10 MiB) |
| --- | --- | --- |
| ファイルオープン | 1 ms 未満 | 21 ms |
| 1 フレーム描画 | 304 µs | 304 µs |
| 1 キー入力 | 8 µs | 10 µs |

lexer は編集された最小行から再開し、折り返しと描画は表示行のみを処理し、rope はファイル中央への挿入・削除を対数時間で行うため、描画およびキー入力の所要時間はファイルサイズに比例して増加しません。CI では 200,000 行と 1,000 行の所要時間比を検証し、先頭行からの全走査混入を検出します。

**VS Code 識別子の採用。** コマンド (`editor.action.commentLine`)、設定 (`editor.tabSize`)、コンテキストキー (`editorHasSelection`) に VS Code と同一の識別子を使用するため、既存の `settings.json` と `keybindings.json` を書き換えずに流用できます。

**フロントエンド非依存のコア。** `deco-tui` および `deco-gui` より下位の crate は端末・ウィンドウ API やファイルシステム I/O に依存しません。両フロントエンドは同一の `deco_tui::Driver` とセルレイアウトを共有し、表示デバイスなしでテスト可能です。

## VS Code 互換性一覧

| VS Code 機能 | deco での対応状況 |
| --- | --- |
| `settings.json` (JSONC、`[language]` 上書き、スコープ階層) | 対応。`ctrl+,` でユーザー設定を開き、`ctrl+s` 保存時に即時リロード |
| `keybindings.json` (chord、`when` 句、`-command` 解除、OS 別キー) | 対応。`ctrl+k ctrl+s` で開き、`ctrl+s` 保存時に即時リロード |
| カラー theme (`colors`、`tokenColors`、`semanticTokenColors`、`include`) | 対応。Marketplace のテーマ拡張もホストプロセス不要で利用可能 (`ctrl+k ctrl+t`) |
| シンタックスハイライト | 23 言語を内蔵 lexer でハイライト（Rust, TypeScript, JavaScript, JSX/TSX, Python, Go, C, C++, C#, Java, Scala, Zig, Nix, JSON, JSONC, TOML, YAML, Shell, Ruby, Lua, SQL, CSS, Makefile, Dockerfile）。[詳細](docs/highlighting.md) |
| コマンド識別子 | 実装済みコマンドはすべて VS Code と同一の識別子を使用 |
| コード拡張機能 (`main`) | コマンドパレットから選択時にサンドボックス化された Node ホストを起動。コマンド登録、メッセージ・status bar 表示、`workspace.fs`、`workspace.applyEdit` に対応し、未実装 API は明示的に拒否。`chat.disableAIFeatures` および `extensions.host.*` に対応。[詳細](docs/extensions.md) |
| リモート開発 (SSH / Container / WSL) | `--remote ssh-remote+host` によるリモート編集・保存、`--remote-install` / `--remote-install-download` によるバイナリ配備、`--forward` ポート転送、リモート側での LSP・Git・統合ターミナル・全文検索、`machine-settings.json` (`remote` スコープ) に対応。拡張機能ホストのみローカル実行。[詳細](docs/remote.md) |
| Language Server (LSP) | 診断 (`F8` / `ctrl+shift+m`)、hover (`ctrl+k ctrl+i`)、定義移動 (`F12`)、参照 (`shift+f12`)、補完 (`ctrl+space`)、シンボル (`ctrl+shift+o`)、`documentHighlight`、semantic tokens、整形 (`ctrl+shift+i`)、`prepareRename`・rename (`F2`)、code action (`ctrl+.`) に対応 |
| スニペット (`*.code-snippets`, `editor.tabCompletion`) | タブストップ、ミラー編集、ネスト、選択肢、正規表現変換、全 VS Code 変数、LSP 補完・`Insert Snippet`・`Tab` 展開に対応。[詳細](docs/snippets.md) |
| 検索と置換 (`ctrl+f`, `ctrl+h`, `ctrl+shift+f`, `ctrl+shift+h`) | リテラル・正規表現 (`alt+r`) 検索、キャプチャグループ置換、1 回の undo で戻せる workspace 横断置換に対応 |
| ナビゲーション (`ctrl+shift+p`, `ctrl+p`, `ctrl+k ctrl+o`, `ctrl+g`, `-g`) | コマンドパレット、Quick Open (`>` コマンド遷移 / `@` シンボル遷移 / `file:line:col` / `:line` 対応)、動的 workspace 切替 (`openFolder`)、行・列ジャンプ、CLI `-g file:line:col`・`--workspace <DIR>` に対応 |
| 画面領域・Zen Mode・ズーム (`ctrl+b`, `ctrl+j`, `ctrl+shift+u`, `ctrl+k z`, `ctrl+=`/`-`/`0`) | side bar (Explorer / Source Control)、panel (Terminal / Problems / Output)、Zen Mode、GUI フォントズームに対応。[詳細](docs/chrome.md) |
| ファイルツリー (`ctrl+shift+e`, `explorer.newFile` ほか) | ディレクトリの遅延展開、`files.exclude` 適用、新規作成・改名・削除、ツリー専用 undo、動的 workspace 切替、リモート接続先での操作に対応。[詳細](docs/files.md) |
| Git (`ctrl+shift+g`, `git.stage`, `git.unstageAll`, `git.cleanAll`, `git.commit`, `git.checkout`) | status bar の branch・変更数表示、バッファ連動 gutter 差分記号、side-by-side diff、個別・一括 stage / unstage / 確認付き discard、commit、事前検査付きローカル branch 切替に対応（リモート接続対応、ネットワーク通信操作は対象外）。[詳細](docs/git.md) |
| 統合ターミナル・タスクランナー (`` ctrl+` ``, `ctrl+shift+b`, `tasks.json`) | TUI / GUI 両対応、複数ターミナルのヘッダタブ切替・中クリック終了、リモートシェル実行、`.deco/tasks.json` / `.vscode/tasks.json` 実行と標準 problem matcher (`$rustc`, `$tsc`, `$gcc`, `$go`) 診断連携に対応。[詳細](docs/terminal.md) |
| 折り返し・括弧操作・自動補完・自動インデント | `editor.wordWrap` (`alt+z`)、`editor.detectIndentation`、`jumpToBracket` (`ctrl+shift+\`)、`selectToBracket`、`editor.autoClosingBrackets`、`editor.autoSurround`、`editor.autoClosingDelete`、`editor.autoIndent`、`editor.trimAutoWhitespace`、`files.trimTrailingWhitespace`、`changeEOL` に対応 |
| 文字エンコーディング (`files.encoding`) | UTF-8、UTF-8 BOM、UTF-16LE/BE、Windows-1252、ISO-8859-1、Shift_JIS、EUC-JP の読み書きとエンコーディング再読込・変換保存に対応（ローカルのみ）。[詳細](docs/configuration.md#文字エンコーディング) |
| 自動保存・外部変更検知・クリップボード | `files.autoSave` (`off` / `afterDelay`)、外部プログラムによる変更の自動再読込と上書き保護、OSC 52 システムクリップボード連携（TUI）に対応 |
| 制御文字・不可視文字保護 | 端末制御文字および双方向制御文字 (Trojan Source 対策)・ゼロ幅文字を代替記号で描画し、生バイトを端末へ送出しない |
| `.tmTheme` (plist) テーマ、`-` スコープ除外 | 非対応 |

設定は `deco` 専用ディレクトリを優先し、存在しない場合は VS Code の設定ディレクトリを読み取り専用フォールバックとして参照します。`deco` がバックグラウンドで設定ファイルを自動書き換えすることはありません。`ctrl+,` または `ctrl+k ctrl+s` で設定ファイルをエディタタブとして開き、明示的に `ctrl+s` で保存した場合のみ `deco` 側の設定ディレクトリに書き込み、その場で設定を再読み込みします。

## 拡張機能サンドボックスの構成

VS Code の拡張機能はユーザーの全権限を持つ任意の JavaScript として動作するため、`~/.ssh` の読み取り、外部通信、任意プロセスの起動を制限なく行えます。`deco` は拡張機能を別プロセスの Node ホストで実行し、以下の 4 層で権限を制限します。

0. **コンテナ隔離**: digest 固定イメージを用い、`--network=none`、`--read-only`、`--cap-drop=ALL`、かつ **workspace をマウントしない**状態で起動します。コンテナランタイム (`podman` または `docker`) が存在しない場合はプロセスモードへ暗黙フォールバックせず起動を拒否します。コンテナなしで実行するにはユーザー設定で `"deco.extensions.sandbox": "process"` を明示します。詳細は[拡張機能とサンドボックス](docs/extensions.md)を参照してください。
1. **Node Permission Model (`--permission`, Node 22.13+)**: JavaScript 層より下でファイルシステム、子プロセス、worker への直接アクセスを遮断します。
2. **ホスト bootstrap**: `fetch` 等のネットワークグローバルを除去し、`fs`、`net`、`http`、`child_process` 等の組み込みモジュール読み込みを拒否します。
3. **Capability broker**: 上記を通過したすべての API 要求を検査します。
   - **既定拒否**: `package.json` の `deco.capabilities` に未宣言の capability は実行時プロンプトも出さず即座に拒否します。
   - **宣言は上限であり付与ではない**: 宣言済み capability であっても、`extensions.permissions.default` (`prompt` / `deny` / `allow`) に従う承認判断が必要です。
   - **正規化パスによるスコープ検査**: `..` やプレフィックス一致 (`/project-secrets` 等) による `workspace` 境界外アクセスを拒否します。

```jsonc
{
  "name": "my-extension",
  "main": "./out/extension.js",
  "deco": {
    "capabilities": [
      { "capability": "readFile", "scope": { "kind": "workspace" } },
      { "capability": "network", "host": "*.example.com" }
    ]
  }
}
```

また、`"chat.disableAIFeatures": true` を設定すると、`deco.ai: true` または VS Code の AI 関連 contribution (`chatParticipants`、`languageModels`、`languageModelTools`、`inlineCompletions`、`chatViewsWelcome`) を持つ拡張機能はコマンドパレットから除外され、起動も拒否されます。`"extensions.host.enabled": false` を設定すると全コード拡張機能の起動を無効化できます。

## リポジトリ構成

```text
crates/
  deco-core       rope バッファ、UTF-16 座標、選択範囲、可逆編集、undo 履歴、検索
  deco-encoding   WHATWG Encoding Standard 準拠の文字エンコーディング実装
  deco-syntax     言語別 lexer（TextMate scope を出力）
  deco-config     JSONC パーサ、スコープ階層解決、スニペット定義読み込み
  deco-keymap     キー表記パーサ、when 句評価器、chord 解決、既定キーマップ
  deco-lsp        LSP クライアント、フレーミング、差分同期、診断、semantic tokens、プロセス監視
  deco-theme      カラー theme 解決（TextMate scope、semantic tokens、include 連鎖）
  deco-editor     フロントエンド・I/O 非依存のエディタセッションとコマンド群
  deco-ext        拡張マニフェスト解析、アクティベーション判定、capability broker
  deco-remote     リモート authority 解析、SSH/WSL/コンテナ transport、フレーミング、サーバ実装
  deco-scm        git コマンド実行、porcelain v2 パーサ、Myers 行差分
  deco-term       統合ターミナル（VT パーサ、画面モデル、キー変換、Unix/ConPTY 疑似端末）
  deco-tui        ターミナルフロントエンド (crossterm) および共通イベントループ Driver
  deco-gui        GPU フロントエンド (winit + wgpu + glyphon、`gui` feature)
  deco            CLI エントリポイント
  deco-e2e        エンドツーエンド検証ハーネスとシナリオ群
extension-host/   サンドボックス化された Node 拡張機能ホストと vscode API shim
xtask/            CI・クロス検証・パッケージング・SVG ドキュメント生成ツール
shell.nix         Nix 開発シェル定義
```

依存方向は単方向であり、`deco-core` は他の `deco-*` crate に依存せず、フロントエンド crate が下位 crate を統合します。

## 未実装機能と現在の制約

テストエクスプローラ UI、自己更新、DAP デバッガなどの大型機能は [Roadmap](docs/roadmap.md) に計画を記載しています。現行実装の主な制約は以下のとおりです。

- **Git のネットワーク操作**: 認証情報を扱う `push`、`pull`、`fetch` は実装していません。
- **ファイルツリーのドラッグ移動と複数 workspace 同時保持**: ドラッグ＆ドロップによる別ディレクトリへの移動、および複数 workspace の同時保持（起動後の単一 workspace 切替 `ctrl+k ctrl+o` は実装済み）は未実装です。
- **ターミナルの画面分割と境界ドラッグリサイズ**: panel は統合ターミナル（複数ターミナルのタブ切替対応）、Problems ビュー、Output ビュー (`ctrl+shift+u`) を提供します。複数ターミナルの横並び分割表示およびマウスドラッグによる境界線リサイズは未実装です。
- **LSP の同期対象**: LSP サーバとリアルタイム同期するのはアクティブなドキュメントのみです。`codeLens` および `inlayHint` は未対応です。
- **拡張機能 API とリモートホスト**: 拡張機能はコマンド実行時のみ起動し、`onLanguage` / `onStartupFinished` による自動起動、エディタ状態参照、Quick Pick、Tree View、Webview、ならびに `process`・`network`・`env`・`clipboard`・`secrets`・`openExternal` の実処理は未接続です。またリモートセッション時も拡張機能ホスト自体はローカルで動作します。
- **全文検索の結果ビュー**: `ctrl+shift+f` の検索結果は永続パネルではなくピッカー一覧として表示されます。正規表現は Rust `regex` crate の構文に従い、先読み・後読み・後方参照は非対応です。
- **GPU フロントエンドの制限**: システムクリップボード連携（コピーはエディタ内保持）、スクロールバー、ミニマップは未実装です。
- **Unicode 視覚類似文字と UAX #14 改行**: 双方向制御文字とゼロ幅文字は代替記号で可視化しますが、`editor.unicodeHighlight.ambiguousCharacters`（ホモグリフ警告）および Unicode UAX #14 禁則折り返しは未実装です。`editor.largeFileOptimizations` は描画・字句解析が常時ウィンドウ境界に制限されているため既定値のみ保持しています。

## ビルドと検証コマンド

CI で実行されるすべての検査は `cargo xtask` サブコマンドとしてローカルで再現できます（Nix 環境では `nix-shell --run "..."` 内で実行できます）。

```console
$ cargo xtask ci                  # fmt、clippy、rustdoc、全単体・E2E テストを実行
$ cargo xtask ci --lint-only      # フォーマットと静的解析のみ実行
$ cargo xtask host-test           # Node 拡張機能ホストの単体・結合テストを実行
$ cargo xtask docs                # docs/img/*.svg を再生成
$ cargo xtask docs --check        # SVG アニメーションが最新コードと一致するか検査
$ cargo xtask deny                # deny.toml に基づく依存・脆弱性・ライセンス検査
$ cargo xtask cross               # Linux 上での Windows / macOS 型検査と Wine テスト
$ cargo xtask cross --check-only  # Wine 実行を除いたクロスターゲット型検査のみ実行
$ cargo xtask dist                # 現在のマシン向けリリースアーカイブを dist/ に生成
$ cargo xtask dist --target aarch64-apple-darwin
```

GPU フロントエンドを含めてビルドする場合:

```console
$ cargo build --release -p deco                  # TUI のみ
$ cargo build --release -p deco --features gui   # TUI + GUI (Linux では libx11, libxkbcommon 等が必要)
```

クロス検証 (`cargo xtask cross`) を非 Nix の Debian/Ubuntu 環境で実行する場合は、対象ターゲットと MinGW / Wine を追加します。

```console
$ rustup target add x86_64-pc-windows-msvc aarch64-pc-windows-msvc \
    x86_64-apple-darwin aarch64-apple-darwin x86_64-pc-windows-gnu
$ sudo apt-get install -y mingw-w64 wine64
$ cargo xtask cross
```

## リリース手順と CI 実行方針

リリースは Git タグ (`git tag -a v0.1.0 -m "deco 0.1.0" && git push origin v0.1.0`) または GitHub Actions の **Release** ワークフロー手動実行から作成します。ワークフローは 7 ターゲットを `cargo xtask dist` でビルドし、`SHA256SUMS` と [CHANGELOG.md](CHANGELOG.md) の該当バージョン節 (`cargo xtask release-notes --tag v0.1.0`) を添えて公開します。該当節が存在しない場合はリリースを失敗させます。

CI は実行時間とランナーコストを最小化するため、日常の検査を Linux ランナーに集約し、高コストな macOS / Windows 実機ランナーとクロス検査をリリース時および `ci:full` ラベル付与時に限定しています。

| トリガ | 実行内容 |
| --- | --- |
| PR への各 push | `check` (fmt, clippy, rustdoc, commitlint, `docs --check`) および `test` (workspace テスト + `host-test`) |
| Dependabot の Cargo 更新 PR | 上記に加え MSRV 検査と `cargo deny` (Linux) |
| `main` へのマージ | `test` のみ（マージ競合以外の意味的衝突を検出） |
| `ci:full` ラベル付き PR / `workflow_dispatch` | 全検査 + `cargo xtask cross`、Linux `dist` 3 ターゲット、MSRV、`cargo deny`、macOS / Windows 実機テスト |
| リリースタグ | パッケージング以外の全検査（パッケージ生成は Release ワークフロー側で全 7 ターゲットを実行） |

## コミット規約

[Conventional Commits](https://www.conventionalcommits.org/) を採用し、CI およびローカルで検査します。

```console
$ cargo xtask commitlint
$ cargo xtask commitlint --range origin/main..HEAD
```

使用可能な type は `feat`、`fix`、`docs`、`style`、`refactor`、`perf`、`test`、`build`、`ci`、`chore`、`revert` です。scope は省略可能で、指定する場合は `deco-` プレフィックスを除いた crate 名（例: `feat(lsp): ...`、`fix(tui): ...`）を用います。破壊的変更には `:` の直前に `!` を付与します。

## Language Server 設定

`deco.lsp.servers` で任意のサーバを設定できます。組み込み既定として `rust-analyzer`、`typescript-language-server`、`gopls`、`pyright`、`clangd`、`nil`、`zls` が定義されており、`PATH` 上に実行ファイルがあれば設定不要で起動します。

```jsonc
{
  "deco.lsp.enabled": true,
  "deco.lsp.servers": {
    "rust-analyzer": {
      "languages": ["rust"],
      "command": "rust-analyzer",
      "args": [],
      "env": { "RA_LOG": "info" },
      "initializationOptions": { "cargo": { "features": "all" } }
    }
  }
}
```

**workspace 設定やリモート `machine-settings.json` で定義されたサーバは起動されません。** クローンしたリポジトリの `.vscode/settings.json` だけで任意プログラムが実行されるのを防ぐため、信頼境界外のサーバ定義は拒否して警告を記録します。使用する場合は内容を確認したうえで自身のユーザー `settings.json` に記述してください。`command` と `args` はシェルを介さず引数ベクタとして直接起動されます。

## 依存関係

ソースコードを取り扱うエディタとして信頼境界を小さく保つため、依存グラフの規模を継続的に管理しています。

| ビルド対象 | サードパーティ crate / パッケージ数 |
| --- | --- |
| `deco` (TUI 標準リリース構成) | 52 |
| `deco --features gui` | 163 |
| `xtask` (開発・CI 用ツール、非配布) | 49 |
| `extension-host` (Node) | **0** |

- **`Cargo.lock` の固定と `--locked` ビルド**: CI と配布ビルドはすべて `--locked` で実行します。
- **`cargo deny` による検査**: [`deny.toml`](deny.toml) に基づき RustSec アドバイザリ、取得元レジストリ (crates.io のみ、git 依存・fork 禁止)、ライセンス、禁止 crate を検査します。
- **GitHub Actions の SHA 固定**: 可変タグではなく commit SHA で固定します。
- **自前実装による依存削減**: 文字エンコーディング ([`deco-encoding`](crates/deco-encoding))、CLI 引数パーサ ([`cli.rs`](crates/deco/src/cli.rs))、統合ターミナル ([`deco-term`](crates/deco-term))、および `--remote-install-download` の SHA-256 検証（ダウンロードと展開は OS 標準の `curl` / `tar` を利用）を自前実装し、不要な依存ツリーを排除しています。
- **拡張機能ホストの npm 依存ゼロ**: 非信頼コードをロードする `extension-host` は外部 npm パッケージを一切使用せず、テストで依存ゼロを強制しています。
