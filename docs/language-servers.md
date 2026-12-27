# Language Server (LSP)

`deco` は拡張機能ホストを介さず Language Server Protocol をネイティブに実装しています（`Content-Length` フレーミング、JSON-RPC 2.0、ライフサイクル管理、位置エンコーディング交渉、差分テキスト同期）。そのため対応する VS Code 拡張機能がなくても、`PATH` 上または設定内の LSP サーバ単体で機能します。

## 診断 (Diagnostics) と Problems ビュー

`textDocument/publishDiagnostics` で届いたエラーと警告の件数を status bar に集計し、`F8` / `shift+F8` でファイル内の出現順に巡回します。

![status bar の診断集計と F8 によるエラー箇所巡回](img/diagnostics.svg)

| キー | コマンド |
| --- | --- |
| `F8` / `shift+F8` | `editor.action.marker.next` / `editor.action.marker.prev` |
| `ctrl+shift+m` | `workbench.actions.view.problems` |

### Problems ビュー

<a id="the-problems-view"></a>

![ctrl+shift+m で 2 ファイルの診断一覧を開き、未オープンの該当箇所へジャンプする動作](img/problems.svg)

`ctrl+shift+m` は [panel](chrome.md) 内に Problems ビューを開き、現在開いていないファイルを含むサーバ上の全診断（`E` / `W` / `I` / `H`）をファイルパス順・行順で一覧表示します。`↑` / `↓` / `home` / `end` またはマウスホイールで移動し、`enter` またはクリックで該当ファイルの対象位置を開きます。

## Hover

![カーソル下のシンボルに対する hover ボックス表示](img/hover.svg)

`ctrl+k ctrl+i` (`editor.action.showHover`) はカーソル下のシンボルのドキュメント・型情報を取得し、status bar を覆わないようカーソルの下（余白がなければ上）にボックス描画します。LSP 各版の `MarkedString` / `MarkupContent` 形式をすべて解釈し、`escape` またはカーソル移動で閉じます。

## コード補完

![補完候補の表示、入力による絞り込み、確定動作](img/completion.svg)

| キー | コマンド |
| --- | --- |
| `ctrl+space` | `editor.action.triggerSuggest` |
| `down` / `up` | `selectNextSuggestion` / `selectPrevSuggestion` |
| `tab` / `enter` | `acceptSelectedSuggestion` |
| `escape` | `hideSuggestWidget` |

`ctrl+space` またはサーバ指定のトリガ文字（`.` や `::` など）で補完リストを開きます。追加入力するとドキュメントへの文字挿入と同時にクライアント側で即座に候補を絞り込み、前方一致・大文字小文字非依存前方一致・部分列一致の順で最良候補を選択します。左端の記号は項目種別（`f` 関数、`v` 値、`t` 型、`m` モジュール、`k` キーワード、`s` スニペット、`·` その他）を表します。`snippetSupport: true` を宣言しており、プレースホルダ付きの補完項目や[ユーザースニペット](snippets.md)も同一リストから展開できます。

## 定義ジャンプ (`F12`)・参照検索 (`shift+f12`)・シンボル一覧 (`ctrl+shift+o`)・出現箇所強調

- **定義移動 (`F12` / `editor.action.revealDefinition`)**: 単一候補なら該当ファイル（別ファイルなら新規または既存タブ）へ直接移動し、複数候補が返った場合はピッカー一覧で選択できます。
- **参照検索 (`shift+f12` / `editor.action.goToReferences`)**: シンボルの全参照箇所を `path:line: 行テキスト` 形式で一覧表示します。未保存のタブ内にある参照箇所はディスクではなく現在の編集バッファから行テキストを取得します。
- **ドキュメントシンボル (`ctrl+shift+o` / `workbench.action.gotoSymbol`)**: ネスト構造の `DocumentSymbol[]` とフラットな `SymbolInformation[]` の双方に対応し、コメント全体 (`range`) ではなく識別子位置 (`selectionRange`) にジャンプします。Quick Open (`ctrl+p`) で `@` を入力した場合も同じシンボル一覧へ遷移します。
- **同一シンボルの出現箇所ハイライト (`textDocument/documentHighlight`)**: サーバが `documentHighlightProvider` を提供する場合、カーソル移動・編集時に現在のファイル内で同じシンボルを参照・代入している全範囲を取得し、テーマの `editor.selectionHighlightBackground`（または `editor.wordHighlightBackground`）で背景を強調描画します。

## Semantic Tokens

<a id="semantic-tokens"></a>

LSP サーバの semantic tokens は宣言情報に基づき型・読み取り専用定数・変数シャドウイング・マクロ等を識別し、[内蔵 lexer](highlighting.md) の着色結果の上にテーマの `semanticTokenColors` を適用します。

![lexer のみの着色、サーバの semantic tokens 適用時、設定無効化時の比較](img/semantic-tokens.svg)

| `editor.semanticHighlighting.enabled` | 動作 |
| --- | --- |
| `true` | 常に有効 |
| `false` | 常に無効 |
| 未指定 / `"configuredByTheme"` (既定) | テーマ自身の `semanticHighlighting` フラグに従う |

テキスト編集直後は座標ずれによる誤着色を防ぐため旧トークンを破棄して再要求し、応答が届くまでの間は lexer の着色を表示します。

## ドキュメント整形 (`ctrl+shift+i`)

`ctrl+shift+i` (`editor.action.formatDocument`) でファイル全体、`ctrl+k ctrl+f` (`editor.action.formatSelection`) で選択範囲を整形します。`editor.tabSize`、`editor.insertSpaces`、`files.trimTrailingWhitespace`、`files.insertFinalNewline`（言語別上書きを含む）をサーバへ渡し、返却された編集群を末尾から単一トランザクション（1 回の `ctrl+z` で復元可能）として適用します。範囲が重複する不正な編集群はドキュメントを壊さないよう適用前に拒否します。

## Code Actions (`ctrl+.`)

<a id="code-actions"></a>

![ctrl+. でサーバが提供する Quick Fix 一覧を開いて適用する動作](img/code-actions.svg)

`ctrl+.` (`editor.action.quickFix`) は選択範囲またはカーソル位置に重なる診断の元 JSON（`data` フィールドを含む）を添えてサーバにアクションを要求します。`codeAction/resolve` による遅延解決および `workspace/executeCommand` 経由の `workspace/applyEdit`（ユーザーが実行要求中の間のみ許可）に対応しています。

## シンボル一括改名 (`F2`)

<a id="rename"></a>

![F2 で未オープンファイルを含む 2 ファイル間のシンボルを改名し ctrl+z で戻す動作](img/rename.svg)

`F2` (`editor.action.rename`) は複数ファイルにまたがるシンボル改名を **`WorkspaceEdit`** として原子的に適用します。サーバが `renameProvider.prepareProvider: true` を宣言している場合は、プロンプトを開く前に `textDocument/prepareRename` を送信して改名可能な位置かを検証し、サーバが返した対象範囲または `placeholder` を初期入力値として使用します（改名不可の位置ではプロンプトを開かず理由を status bar に表示します）。

1. すべての対象 URI が通常ファイルであること、サーバが指定したドキュメントバージョンが現在と一致していること、編集範囲に重複がないことを適用前に全件検証します。1 件でも不整合があれば何も書き換えずに拒否します。
2. 開いていない対象ファイルは勝手にディスクへ書き込まず、未保存の変更を持つタブとして開きます（`ctrl+k s` で確認後に一括保存できます）。
3. 変更された全タブが共通の undo グループ番号を記録するため、どのタブからでも **1 回の `ctrl+z`** で改名全体を取り消せます。なお、ファイル自体の作成・改名・削除を伴う LSP リソース操作はテキスト編集との不整合を防ぐため拒否して通知します。

## サーバ設定と信頼境界

<a id="configuring-a-server"></a>

組み込み既定として `rust-analyzer` (Rust)、`typescript-language-server` (TypeScript/JavaScript)、`gopls` (Go)、`pyright` (Python)、`clangd` (C/C++)、`nil` (Nix)、`zls` (Zig) を定義しています。`deco.lsp.servers` にユーザー定義を追加すると同じ言語の組み込み定義より優先されます。

```jsonc
{
  "deco.lsp.enabled": true,
  "deco.lsp.servers": {
    "rust-analyzer": {
      "languages": ["rust"],
      "command": "rust-analyzer",
      "args": [],
      "initializationOptions": { "cargo": { "features": "all" } }
    }
  }
}
```

**workspace 設定 (`.vscode/settings.json` / `.deco/settings.json`) およびリモート `machine-settings.json` 内のサーバ定義は実行されません。** リポジトリを開いたりリモートホストへ接続したりしただけで任意プログラムが起動することを防ぐため、信頼境界外の定義は拒否して問題リストに記録し、信頼済みの候補（ユーザー設定または組み込み定義）へフォールバックします。

## 現在の制約

- `codeLens` および `inlayHint` は未要求です。
- サーバとリアルタイム同期するのは現在アクティブなドキュメントのみです（増分同期 `textDocumentSync.change: 2` に対応）。
