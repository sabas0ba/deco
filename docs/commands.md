# コマンドとナビゲーション

`deco` の全操作は VS Code と同じコマンド識別子を持ちます。キーバインドを持たないコマンドも含め、コマンドパレットから一覧・検索して実行できます。

## コマンドパレット

`ctrl+shift+p`（または `F1`）は現在実行可能な全コマンドをインクリメンタルに絞り込みます。`↑` / `↓`（またはマウスホイール）で選択し、`enter`（またはクリック）で実行、`escape` で閉じます。

![コマンドパレットを絞り込んで Toggle Line Comment を実行する動作](img/command-palette.svg)

各行の左側にコマンドタイトル、右側に `keybindings.json` で使用するコマンド識別子（拡張機能提供コマンドの場合は拡張機能名）を表示します。絞り込みは以下の優先度で自動的に最良一致を先頭選択します。

1. タイトルの先頭一致（例: `go` → **Go** to Line）
2. タイトル内の単語先頭一致（例: `line` → Toggle **Line** Comment）
3. タイトルの部分一致
4. コマンド識別子の部分一致（例: `commentLine` → Toggle Line Comment）
5. タイトルに対する順序付き部分列一致（例: `gtl` → **G**o **t**o **L**ine）

## Quick Open (`ctrl+p`) と `file:line:column` 移動

`ctrl+p` (`workbench.action.quickOpen`) は workspace 内のファイルを一覧表示し、選択したファイルをタブで開きます。

![ファイル一覧を絞り込んで新規タブで開く動作](img/quick-open.svg)

- **`file:line[:column]` ジャンプ**: `main.rs:42` や `src/main.rs:42:5` のように入力すると、`:42:5` を除いたファイル名で候補を絞り込み、開いた直後に指定した 1 始まりの行・列へカーソルを移動します。
- **アクティブファイル内の `:line[:column]` ジャンプ**: 先頭をコロンにして `:42` や `:42:5` と入力して `enter` を押すと、`ctrl+g` と同様に現在のファイル内の指定行・列へ即座に移動します。
- **先頭 `>` / `@` によるモード遷移**: Quick Open 内で先頭に `>` を入力するとそのままコマンドパレットへ遷移し、`@` を入力すると現在のドキュメントのシンボル一覧 (`workbench.action.gotoSymbol`) へ遷移します（LSP のシンボル応答到着前に入力した絞り込み文字列もそのまま維持されます）。
- **最近表示したファイルの優先表示**: 同一セッション内で画面に表示した履歴（最大 64 件）を記憶し、一致スコアが同点の候補では直近に開いていたファイルを上位に並べます。
- **除外規則と走査上限**: `files.exclude` の glob 設定および `.git`、`node_modules`、`target`、`dist`、`build`、`.venv`、`__pycache__` などの生成物ディレクトリを除外します。最大 10,000 ファイルまたは深さ 24 階層で走査を打ち切り、上限に達した場合は status bar で通知します。

なお、コマンドライン起動時にも `deco -g src/main.rs:42:5`（既存ファイルであれば `-g` 省略時も認識）や `deco --workspace <DIR>` を指定できます。

## 設定・キーバインド・テーマ・言語モード

- **設定ファイルを開く (`ctrl+,` / `workbench.action.openSettings`)**: `deco` のユーザー `settings.json` をタブで開きます（未作成時は空の JSON オブジェクト雛形を生成）。編集して `ctrl+s` で保存すると、再起動なしで全タブの設定とカラー theme が即座に再読み込みされます。
- **キーバインド設定を開く (`ctrl+k ctrl+s` / `workbench.action.openGlobalKeybindings`)**: `deco` のユーザー `keybindings.json` をタブで開き、`ctrl+s` 保存時にキーマップを即座に再構築します。
- **カラー theme 切替 (`ctrl+k ctrl+t` / `workbench.action.selectTheme`)**: 組み込みテーマおよびインストール済み拡張機能のテーマを切り替えます。
- **言語モード変更 (`ctrl+k m` / `workbench.action.editor.changeLanguageMode`)**: アクティブドキュメントの言語識別子を切り替えます。

## シンボル移動 (`ctrl+shift+o`)

<a id="go-to-symbol"></a>

`ctrl+shift+o` (`workbench.action.gotoSymbol`) は LSP サーバが報告した現在のファイル内のシンボルを定義順に表示し、選択箇所へジャンプします。親スコープを含む修飾名（例: `Counter.bump`）とシンボル種別（`struct`, `method` など）を併記するため、同名のメソッドやフィールドを区別して絞り込めます。

![ドキュメント内のシンボルを絞り込んでジャンプする動作](img/go-to-symbol.svg)

## パス指定オープン (`ctrl+o`) とフォルダ切り替え (`ctrl+k ctrl+o`)

- **ファイルを開く (`ctrl+o` / `workbench.action.files.openFile`)**: 現在のファイルの親ディレクトリを初期入力（非選択状態）としてパス入力プロンプトを開きます。`~` 展開と workspace 相対パス解決に対応しており、workspace 外のファイルを開く用途に使用します。
- **フォルダを開く (`ctrl+k ctrl+o` / `workbench.action.files.openFolder`)**: ローカルセッション上で作業対象の workspace ルートディレクトリを動的に切り替えます。切り替え先の `.deco/settings.json` / `.vscode/settings.json` および workspace スニペット (`*.code-snippets`) を再読み込みし、[ファイルツリー](files.md)、Quick Open、全文検索、拡張機能ホストの workspace 境界、LSP サーバ、Git ステータスを新しいルートで再初期化します。

## タスク実行 (`ctrl+shift+b`)

workspace 内の `.deco/tasks.json`（優先）または `.vscode/tasks.json` に定義されたタスクを[統合ターミナル](terminal.md#タスクランナー連携-tasksjson)上で実行します。

| キー | コマンド | 動作 |
| --- | --- | --- |
| `ctrl+shift+b` | `workbench.action.tasks.build` | 既定の `build` タスクを実行（複数候補時はピッカー表示） |
| コマンドパレット | `workbench.action.tasks.test` | 既定の `test` タスクを実行（複数候補時はピッカー表示） |
| コマンドパレット | `workbench.action.tasks.runTask` | 全定義タスクを一覧表示して選択実行 |

## Workspace 全文検索 (`ctrl+shift+f`)

<a id="search-in-files"></a>

`ctrl+shift+f` (`workbench.action.findInFiles`) は検索クエリ（選択範囲、カーソル下の単語、または直前の検索語を初期選択）を入力して workspace 内の全テキストファイルを検索し、`path:line: 該当行テキスト` の一覧を表示します。

![workspace を全文検索して結果箇所を開く動作](img/search-in-files.svg)

| キー | コマンド |
| --- | --- |
| `ctrl+shift+f` | `workbench.action.findInFiles` |
| `ctrl+shift+h` | `workbench.action.replaceInFiles`（[横断置換](find-and-replace.md#replacing-across-the-workspace)） |
| `alt+c` / `alt+w` / `alt+r` | 大文字・小文字区別 / 単語単位 / 正規表現の切り替え |

全文検索の検索オプションはファイル内検索 (`ctrl+f`) とは独立して保持されます。バイナリファイルおよび 1 MiB 超のファイルをスキップし、最大 500 件の一致で打ち切ります（上限到達時はさらに一致が存在しうる旨を status bar に表示します）。

## 行移動 (`ctrl+g`)

`ctrl+g` (`workbench.action.gotoLine`) は `12` または `12:5`（1 始まりの `行:列`）を受け付けてカーソルを移動します。総行数を超える行番号を指定した場合は有効範囲（例: `line 99 is outside 1-42`）を通知します。

![ctrl+g で 4 行目へ移動する動作](img/go-to-line.svg)

## 未実装コマンドの明示通知

既定キーマップに割り当てられたすべてのコマンドは、動作するか、未実装である理由を status bar に明示するかのいずれかとなるよう全件テストで保証しています。たとえば未実装の `deco.remote.showMenu` は無反応になるのではなく `Remote menu is not implemented yet` と表示し、`keybindings.json` のタイプミスによる未知のコマンド名は `there is no command ...` として区別して報告します。

## 現在の制約

- `ctrl+shift+f` の全文検索結果はピッカー一覧として表示され、永続的な検索結果サイドパネルは未実装です。
