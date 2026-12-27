# スニペット

スニペットは入力用フィールド（タブストップ）を含むテンプレートです。`deco` は LSP サーバの補完項目と、VS Code 形式で記述されたユーザースニペットファイルの双方を同一の構文・キー操作で展開します。

## フィールドの入力と移動

展開直後は最初のタブストップが選択状態になります。文字を入力すると既定値を置換し、`tab` で番号順に次のフィールドへ、`shift+tab` で前のフィールドへ移動します。`$0` が最終カーソル位置となり、`escape` を押すと現在のテキストを保ったままスニペットモード (`inSnippetMode`) を抜けます。

![スニペットのフィールド編集と Tab 移動](img/snippet-tabstops.svg)

- **同一番号のミラー編集**: `${1:name} = $1` のように同じ番号が複数箇所にある場合、マルチカーソルとして同時に選択・編集されます。
- **ネストしたフィールド**: `${1:call(${2:arg})}` では `tab` で外側から内側へ進み、外側全体を書き換えた場合は内側のストップを自動的にスキップします。
- **選択肢 (`choice`)**: `${1|pub,pub(crate)|}` に到達すると候補リストが開き、選択した値が全ミラー箇所に 1 つの undo ステップで反映されます。

## 対応変数一覧

展開時に VS Code 標準のスニペット変数を解決します（`$TM_FILENAME`、`${TM_FILENAME}`、既定値付き `${TM_FILENAME:untitled}` に対応）。変数展開結果が再パースされることはないため、選択テキスト内に `$1` が含まれていてもリテラルとして安全に挿入されます。

| 変数名 | 展開される値 |
| --- | --- |
| `TM_FILENAME` / `TM_FILENAME_BASE` | ファイル名（拡張子あり / 最終拡張子なし。Untitled 時は空） |
| `TM_DIRECTORY` / `TM_FILEPATH` | 親ディレクトリパス / ファイルの絶対パス |
| `RELATIVE_FILEPATH` | workspace ルートからの相対パス（workspace 外ではフルパス） |
| `TM_LINE_INDEX` / `TM_LINE_NUMBER` | カーソル行番号（0 始まり / 1 始まり） |
| `TM_CURRENT_LINE` / `TM_CURRENT_WORD` | 現在行の文字列（改行除く） / カーソル位置の単語 |
| `TM_SELECTED_TEXT` | プライマリ選択範囲のテキスト（未選択時は空） |
| `CURSOR_INDEX` / `CURSOR_NUMBER` | `0` および `1` |
| `CLIPBOARD` | `deco` 内で最後にカットまたはコピーしたテキスト |
| `WORKSPACE_NAME` / `WORKSPACE_FOLDER` | workspace ディレクトリ名 / パス |
| `LINE_COMMENT`, `BLOCK_COMMENT_START`, `BLOCK_COMMENT_END` | 現在の言語のコメント記号 |
| `CURRENT_YEAR`, `CURRENT_YEAR_SHORT`, `CURRENT_MONTH`, `CURRENT_MONTH_NAME`, `CURRENT_MONTH_NAME_SHORT`, `CURRENT_DATE`, `CURRENT_DAY_NAME`, `CURRENT_DAY_NAME_SHORT` | ローカル時刻に基づく年月日・曜日名 |
| `CURRENT_HOUR`, `CURRENT_MINUTE`, `CURRENT_SECOND`, `CURRENT_SECONDS_UNIX`, `CURRENT_TIMEZONE_OFFSET` | 24 時間表記の時分秒、UNIX 秒、UTC オフセット（例: `+09:00`） |
| `RANDOM`, `RANDOM_HEX`, `UUID` | 6 桁乱数（10 進 / 16 進）、Version 4 UUID（暗号用途ではない） |

## 正規表現変換 (Transforms)

`/regex/format/options` 形式の変換に対応しています。たとえば変数変換 `${TM_FILENAME_BASE/(.*)/${1:/pascalcase}/}` は `my_file` を展開時に `MyFile` へ変換し、タブストップ変換 `${1:name}: ${1/(.*)/${1:/upcase}/}` はストップ `1` から移動した時点で変換結果を更新します。書式修飾子 `/upcase`、`/downcase`、`/capitalize`、`/camelcase`、`/pascalcase` および条件分岐 `${1:+if}`、`${1:?if:else}`、`${1:-else}`、オプション `g` / `i` / `m` / `s` / `u` を利用できます（正規表現構文は `regex` crate に準拠）。

## ユーザースニペット定義と起動方法

<a id="your-own-snippets"></a>

JSONC 形式の VS Code スニペットファイルをそのまま読み込みます。`deco` の設定ディレクトリに `snippets/` が存在しない場合は VS Code の `snippets/` ディレクトリへフォールバックします。

```jsonc
{
  "Print to console": {
    "prefix": ["log", "print"],
    "body": ["console.log('$1');", "$0"],
    "description": "Log output to the console",
    "scope": "javascript,typescript"
  }
}
```

| 配置場所 | 適用対象 |
| --- | --- |
| 設定ディレクトリ内 `snippets/<language>.json` | 該当言語のみ（`scope` は無視） |
| 設定ディレクトリ内 `snippets/*.code-snippets` | `scope` で指定された言語（未指定時は全言語） |
| workspace 内 `.deco/*.code-snippets` / `.vscode/*.code-snippets` | 上記と同じ（プロジェクト共有用） |

ユーザースニペットは以下の 3 通りの方法で利用できます。

1. **補完リスト (`ctrl+space`)**: LSP サーバの補完候補と並んで `prefix` が表示されます（LSP サーバがない言語でも利用可能）。
2. **Tab 補完 (`editor.tabCompletion`)**: `"editor.tabCompletion": "on"` または `"onlySnippets"` を設定すると、カーソル直前の単語が現在の言語のスニペット `prefix` と完全一致するときに `tab` キーだけで即座にスニペットへ展開します。
3. **コマンド・キーバインド (`editor.action.insertSnippet`)**: コマンドパレットの `Insert Snippet` から名前で選択して挿入できるほか、`keybindings.json` の `args` に `{ "name": "Print to console" }` や `{ "snippet": "console.log($1)" }` を直接指定できます。

## 現在の制約

- リモートセッションではローカルマシンのユーザースニペットを読み込みますが、リモート側 workspace 内の `.vscode/*.code-snippets` は読み込みません。
