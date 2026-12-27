# シンタックスハイライト

配色は VS Code テーマと同じ TextMate scope マッチング規則に従って解決されるため、既存の VS Code カラー theme がそのまま適用されます。

![同一テーマで着色された Rust、TypeScript、Python、TOML、JSON](img/highlighting.svg)

## 仕組み

`deco-syntax` は対応言語ごとの内蔵 lexer でトークンに TextMate scope 名を付与し、`deco-theme` が各トークンの **scope スタック**（第 1 層が言語の `source.*`、第 2 層がトークン種別の scope）から描画スタイルを解決します。

| 出力される scope | 対象 |
| --- | --- |
| `keyword.control` | `if`, `fn`, `return` などの予約語 |
| `entity.name.type` | `String`, `int`, および命名慣習上型を表す大文字始まり識別子 |
| `entity.name.function` | 直後に `(` が続く識別子 |
| `constant.language` | `true`, `null`, `nil`, `None` などの組み込み定数 |
| `constant.numeric` | 数値リテラル |
| `string.quoted.double`, `string.quoted.single` | 文字列リテラル |
| `comment.line.double-slash`, `comment.block` | 行コメント・ブロックコメント |

トークン種別ごとに単一の静的文字列を共有するため、scope には言語サフィックス（`.rust` 等）を付与せず `keyword.control` の形式で出力します。TextMate テーマのセレクタはセグメント単位の前方一致で評価されるため、`keyword` や `keyword.control` を対象とする標準的なテーマ規則に適合します。

## 対応言語

Rust、TypeScript、JavaScript（`typescriptreact` / `javascriptreact` を含む）、Python、Go、C、C++、C#、Java、Scala、Zig、Nix、JSON、JSONC、TOML、YAML、Shell (`shellscript`)、Ruby、Lua、SQL、CSS、Makefile（`Justfile` を含む）、Dockerfile の 23 言語に対応しています。

Markdown、HTML、XML はマークアップ階層や埋め込み言語をキーワード表ベースの lexer で表現できないため、内蔵 lexer では平文色で描画します。新規言語の追加は `crates/deco-syntax/src/languages.rs` へのテーブル定義のみで完結します。

## 言語モードの手動選択

<a id="choosing-the-language-yourself"></a>

ファイルオープン時は拡張子またはファイル名（`Makefile`、`Justfile`、`Dockerfile`、`Cargo.toml`、`flake.lock` など）から言語を自動判定します。拡張子がないファイルや別の言語として扱いたい場合は `ctrl+k m` (`workbench.action.editor.changeLanguageMode`) で言語を選択できます。

![.txt ファイルの言語モードを TOML に切り替える動作](img/language-mode.svg)

一覧の右列には言語識別子（`settings.json` の `[toml]` セクションや LSP サーバの `languages` 指定、コンテキストキー `editorLangId` に使われる ID）が表示されます。先頭の **Auto Detect** を選ぶとファイル名からの自動判定に戻ります。言語モードの変更はテキストのバイト列を変更しないため undo 対象にはなりません。

## Lexer と LSP Semantic Tokens の役割分担

<a id="why-not-tree-sitter"></a>

内蔵ハイライタは構文解析器ではなく字句解析器 (lexer) です。複数行コメント（Rust や Nix のネスト可能なブロックコメント、Nix の `'' ... ''` 複数行文字列、Python の三重引用符文字列など）の行間状態は保持しますが、宣言に基づく型と変数の区別、マクロと関数の区別、文字列内埋め込み言語のハイライトは行えません。これらの意味的な着色は LSP サーバが提供する **[Semantic Tokens](language-servers.md#semantic-tokens)** を lexer の着色結果の上に重ねることで補完します。

**Tree-sitter を採用していない理由。** Tree-sitter の各言語文法は生成された C コードを全ターゲット向けにコンパイルする必要があり、言語ごとの外部 crate 依存と C ツールチェーン要件が加わります。`deco` は依存グラフの最小化と高速ビルドを優先し、TUI 構成を 52 crate・C コンパイラ不要に保っています。

## パフォーマンス

各行先頭時点の lexer 状態をキャッシュし、画面に表示される行のみトークンスパンを計算します。編集時は変更された行以降のキャッシュのみを無効化するため、通常の編集・描画コストはファイルサイズに依存せずウィンドウ行数に比例します。
