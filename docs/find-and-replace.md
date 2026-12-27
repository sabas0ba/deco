# 検索と置換

検索は既定でリテラル一致であり、`alt+r` で[正規表現モード](#regular-expressions)に切り替わります。ファイル内検索バーはアクティブなドキュメントを対象とし、プロジェクト全体の検索には [`ctrl+shift+f`](commands.md#search-in-files)、一括置換には下記の [`ctrl+shift+h`](#replacing-across-the-workspace) を使用します。

## ファイル内検索

`ctrl+f` (`actions.find`) は選択範囲があればそれを初期クエリ（全選択状態）として検索バーを開きます。`enter` / `F3` で次の一致、`shift+enter` / `shift+F3` で前の一致へ移動します。`alt+c`（大文字・小文字区別）、`alt+w`（単語単位）、`alt+r`（正規表現）で検索条件を切り替え、有効な項目はバー右側の `[aa ww rr]` が大文字表示になります。

![検索バーを開き、一致箇所を順に移動し、単語単位一致を切り替える動作](img/find.svg)

| キー | コマンド |
| --- | --- |
| `ctrl+f` | `actions.find` |
| `F3` / `enter` | `editor.action.nextMatchFindAction` |
| `shift+F3` / `shift+enter` | `editor.action.previousMatchFindAction` |
| `alt+c` / `alt+w` / `alt+r` | `toggleFindCaseSensitive` / `toggleFindWholeWord` / `toggleFindRegex` |
| `escape` | `closeFindWidget` |

一致箇所はテーマの `editor.findMatchHighlightBackground`、現在選択中の一致箇所は `editor.findMatchBackground` で強調され、`3 of 7` の形式で位置が表示されます。検索バーを閉じた状態でも `F3` で直前のクエリ（未設定時は選択文字列またはカーソル下の単語）を検索できます。

## ファイル内置換

`ctrl+h` (`editor.action.startFindReplaceAction`) は検索バーに 2 行目の置換入力欄を開きます。`tab` / `shift+tab` で検索欄と置換欄を移動し、置換欄での `enter` で現在の一致を置換して次へ進み、`ctrl+alt+enter` でファイル内の全一致を **1 つの undo ステップ**として一括置換します。

![置換欄を開いて全一致を一括置換する動作](img/replace.svg)

| キー | コマンド |
| --- | --- |
| `ctrl+h` | `editor.action.startFindReplaceAction` |
| `enter` (置換欄フォーカス時) | `editor.action.replaceOne` |
| `ctrl+alt+enter` | `editor.action.replaceAll` |
| `tab` / `shift+tab` | `deco.find.toggleField` |

カーソルが一致箇所上にない状態で `replaceOne` を実行した場合は、誤置換を防ぐため置換せず最も近い一致箇所への移動のみを行います。また、置換後の文字列が元の文字列と同一になる箇所はスキップし、不要な未保存フラグや空の undo 履歴を作りません。

## 正規表現

<a id="regular-expressions"></a>

`alt+r` はファイル内検索バーおよび `ctrl+shift+f` / `ctrl+shift+h` プロンプトの双方で正規表現検索を有効にします。

![正規表現モードへ切り替えキャプチャグループを用いて置換する動作](img/regex.svg)

正規表現エンジンには入力長に対して線形時間で動作する Rust の [`regex`](https://docs.rs/regex/1/regex/#syntax) crate を使用しているため、特定のパターンで検索がハングすることはありません。JavaScript 正規表現との差異は以下のとおりです。

- 先読み・後読み (`(?=…)`, `(?<!…)`) およびパターン内の後方参照 (`\1`) は非対応であり、構文エラーとして報告されます。
- `^` と `$` は各行の行頭・行末にマッチします。`.` は改行にマッチしませんが、`\n` を含むパターンは複数行にまたがってマッチします。
- 長さ 0 の一致はスキップされます。

正規表現モードでの置換文字列では以下の参照が展開されます（大文字・小文字変換 `\u` / `\L` 等は非対応）。

| 記述 | 展開内容 |
| --- | --- |
| `$1` … `$99` | 対応するキャプチャグループ（不参加グループは空文字、存在しないグループ番号はリテラル） |
| `$0`, `$&` | マッチ全体 |
| `$$` | リテラルの `$` |
| `\n`, `\t`, `\\` | 改行、タブ、バックスラッシュ |

## Workspace 横断一括置換

<a id="replacing-across-the-workspace"></a>

![ctrl+shift+h で未オープンファイルを含む 2 ファイルを一括置換し ctrl+z で取り消す動作](img/replace-in-files.svg)

`ctrl+shift+h` (`workbench.action.replaceInFiles`) は最初に検索クエリ、次に置換文字列を入力する 2 段階プロンプトを開き、workspace 内の全対象ファイルを一括置換します。

- **単一 undo ステップのトランザクション**: LSP rename と同じ [`WorkspaceEdit`](language-servers.md#rename) 基盤で適用され、いずれかの対象タブで 1 回 `ctrl+z` を押すだけで全ファイルの置換が一括で元に戻ります。
- **ディスクへの直接上書きを行わない安全設計**: 開いていなかった一致ファイルは未保存の変更を持つタブとして開かれ、内容を確認してから `ctrl+k s` で一括保存できます。既に開いて編集中のタブに対してはディスク上の古い内容ではなく現在のバッファ上で一致位置を再計算して置換します。
- **リモート対応と検索上限通知**: [リモートセッション](remote.md)では接続先マシン上で検索・読み取り・編集が完結します。検索件数上限に達していた場合は未置換の一致が残っている可能性を status bar に明記します。

## 検索入力欄のフォーカスと単語境界判定

検索バーにフォーカスがある間は `editorTextFocus` が `false`、`textInputFocus` が `true` となるため、`ctrl+v`・`ctrl+a`・`ctrl+c`・`ctrl+x` は背後のドキュメントではなく検索入力欄に対して動作します。

また、単語単位検索 (`alt+w`) において VS Code は検索語を無条件に `\b...\b` で囲むため `(` の検索挙動が不自然になりますが、`deco` は検索語の先頭・末尾が単語構成文字である端のみに単語境界制約を課すため、記号を含む検索でも直感的に一致します。
