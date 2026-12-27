# 統合ターミナル

![ctrl+` でターミナルを開き、2 つのコマンドを実行し、エディタ本文とターミナルを行き来する動作](img/terminal.svg)

`` ctrl+` `` は [panel](chrome.md) 内にシェルを起動してキーボードフォーカスを移します。ターミナルにフォーカスがある状態で再度 `` ctrl+` `` を押すと、シェルプロセスを継続させたまま panel を閉じてエディタ本文にフォーカスを戻します。シェルは workspace ルートディレクトリを作業ディレクトリとして起動します。TUI・GUI の両フロントエンドおよびリモートセッションで利用できます。

| キー | コマンド |
| --- | --- |
| `` ctrl+` `` | `workbench.action.terminal.toggleTerminal` |
| `` ctrl+shift+` `` | `workbench.action.terminal.new` |
| `ctrl+pagedown` / `ctrl+pageup` (macOS: `cmd+shift+]` / `cmd+shift+[`) | `workbench.action.terminal.focusNext` / `workbench.action.terminal.focusPrevious` |
| `shift+pageup` / `shift+pagedown` | `workbench.action.terminal.scrollUpPage` / `workbench.action.terminal.scrollDownPage` |
| `ctrl+home` / `ctrl+end` | `workbench.action.terminal.scrollToTop` / `workbench.action.terminal.scrollToBottom` |
| `ctrl+shift+v` (macOS: `cmd+v`) | `workbench.action.terminal.paste` |
| `ctrl+shift+c` (macOS: `cmd+c`, 選択範囲があるとき) | `workbench.action.terminal.copySelection` |
| コマンドパレット | `workbench.action.terminal.kill` |

履歴スクロール用キーは通常画面でのみ履歴をスクロールし、`vim` や `less` など代替画面 (alternate screen) を使用するフルスクリーンプログラム実行中はそのプログラムへ渡されます。シェルが終了すると終了コードを status bar に表示し、次のキー入力でターミナルを閉じます。

## 複数ターミナルの管理とタブ操作

`` ctrl+shift+` ``（端末エミュレータ側がこのキー組合せを区別しない場合はコマンドパレットの `Terminal: Create New Terminal`）で追加のシェルインスタンスを起動できます。各インスタンスは独立した画面・スクロールバック履歴・プロセスを持ち、2 つ以上のターミナルが存在する場合は panel 見出しに `TERMINAL 2/2  1  [2]`（タスク実行用ターミナルでは `[2: build]` のようにラベル付き）のタブ一覧を表示します。`ctrl+pagedown` / `ctrl+pageup` またはタブの左クリックで切り替え、`workbench.action.terminal.kill` またはタブの中クリックで該当シェルを終了します。

## シェルへ渡すキーとエディタが処理するキー

ターミナルがフォーカスを持っている間、以下のエディタ制御コマンドを除くすべてのキー入力は xterm 互換シーケンス (`TERM=xterm-256color`) に符号化されてシェルへ送られます。

- 上表のターミナル操作コマンド
- `ctrl+j`、`ctrl+b`、`ctrl+shift+p`、`ctrl+p`、`ctrl+q`、`ctrl+shift+m`（[Problems ビュー](language-servers.md#the-problems-view)）、`ctrl+shift+u`（[Output ビュー](chrome.md#output-ビュー)）、`ctrl+shift+b`（ビルドタスク実行）
- 他領域へフォーカスを移すコマンド（`ctrl+1`、`ctrl+2`、`ctrl+shift+e`、`ctrl+shift+g`、`workbench.action.focusActiveEditorGroup`）

`ctrl+k` などの chord プレフィックスはターミナル内ではエディタに奪われずシェルへそのまま渡されるため、シェル上の行末削除 (`ctrl+k`) が通常どおり機能します。bracketed paste 有効時はペースト文字列内の終了シーケンスを除去してから送出し、貼り付け途中での意図しないコマンド実行を防ぎます。

## シェルプロファイルとセキュリティ境界

使用するシェルは VS Code と同じ設定キーで指定できます。未設定時は Unix で `$SHELL`（フォールバック `/bin/sh`）、Windows で `%COMSPEC%`（フォールバック `cmd.exe`）を起動します。

```jsonc
{
  "terminal.integrated.defaultProfile.linux": "bash",
  "terminal.integrated.profiles.linux": {
    "bash": { "path": "bash", "args": ["-l"], "env": { "HISTSIZE": "5000" } }
  }
}
```

**プロファイル設定はユーザー設定 (`Scope::User`) からのみ読み込まれます。** クローンしたリポジトリの `.vscode/settings.json` や接続先マシンの `machine-settings.json` が任意の実行ファイルを指定してターミナル起動時に実行させることを防ぐため、信頼境界外のプロファイル定義は無視して警告リストに記録します。

環境変数には `TERM=xterm-256color`、`COLORTERM=truecolor`、`TERM_PROGRAM=deco`、`TERM_PROGRAM_VERSION` が設定され、その上からプロファイルの `env` が適用されます。`terminal.integrated.scrollback`（既定 `1000`）および `terminal.integrated.drawBoldTextInBrightColors`（既定 `true`）に対応しています。

## リモートセッションでの動作

<a id="in-a-remote-session"></a>

[リモートセッション](remote.md)では、`` ctrl+` `` はファイルサーバと同じ transport（SSH、コンテナ、WSL）経由で接続先マシン上に `deco --pty --workspace DIR --stdio` を起動し、リモートの workspace ディレクトリでリモートユーザーの既定シェルを実行します。キー入力・ウィンドウサイズ変更・出力・終了コードは標準入出力上のバイナリフレームで中継されます。

## 内部構成 (`deco-term`)

外部の端末エミュレーション crate を追加せず、`deco-term` crate で実装しています。

- **VT パーサ**: [vt100.net](https://vt100.net/emu/dec_ansi_parser) の DEC 互換状態機械に基づく UTF-8 パーサです。
- **画面モデル**: カーソル移動、消去、文字・行の挿入削除、スクロール領域、タブストップ、DEC 罫線文字、16 色 / 256 色 / TrueColor SGR、全角・結合文字、代替画面 (47 / 1047 / 1049)、bracketed paste、マウスレポートモード (1000 / 1002 / 1003 / 1006) を処理します。配色はテーマの `terminal.*` キーを参照します。
- **疑似端末 (PTY)**: Unix では `libc` の `openpty` / `fork` / `execve`、Windows では `windows-sys` の ConPTY と `CreateProcessW` を直接呼び出します。ターミナル内プログラムから送られた OSC 52 等がエディタ本体やホストのクリップボードを書き換えることはありません。

## タスクランナー連携 (`tasks.json`)

workspace 直下の `.deco/tasks.json`（優先）または `.vscode/tasks.json` から JSONC 形式でタスク定義を読み込み、専用の統合ターミナルタブ上で実行します。

- **コマンド**: `ctrl+shift+b` (`workbench.action.tasks.build`)、`workbench.action.tasks.test`、`workbench.action.tasks.runTask`。`group` が `"build"` / `"test"` または `{"kind": "build" | "test", "isDefault": true}` のタスクを判別し、既定タスクが 1 件に定まらない場合はピッカーを表示します。
- **実行方式と変数展開**: `"type": "shell"`（ユーザーの既定シェル経由で実行）および `"type": "process"`（シェルを介さず直接起動）に対応し、`command`・`args`・`options.cwd`・`options.env` 内の `${workspaceFolder}`、`${workspaceFolderBasename}`、`${file}`、`${relativeFile}`、`${fileBasename}`、`${fileBasenameNoExtension}`、`${fileDirname}`、`${fileExtname}`、`${lineNumber}`、`${pathSeparator}` を展開します。
- **セキュリティ境界**: リポジトリを開いただけで任意コマンドが実行されるのを防ぐため、`runOptions.runOn: "folderOpen"` などの自動実行指定は常に無視し、ユーザーが明示的にタスク実行コマンドを呼び出した場合のみ起動します。
- **Problem Matcher**: `"problemMatcher"` に指定された `$rustc`、`$tsc`、`$gcc`、`$go`（配列指定も可）でターミナル出力をストリーミング解析し、検出したエラー・警告をエディタの診断ストア、[Problems ビュー](language-servers.md#the-problems-view) (`ctrl+shift+m`)、および `F8` 巡回へ反映します。

## 現在の制約

- 複数ターミナルの横並び画面分割表示は未実装です。
- `terminal.integrated.cwd`、`terminal.integrated.env.*`、`terminal.integrated.commandsToSkipShell` の個別カスタマイズは未実装です。
