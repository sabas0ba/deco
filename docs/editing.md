# テキスト編集

コマンドにはすべて VS Code と同一の識別子（例: `deco.comment` ではなく `editor.action.commentLine`）を使用します。そのため既存の `keybindings.json` に記述されたバインドはそのまま同じコマンドを参照します。

## 行操作・コメント・テキスト変換

`alt+up` / `alt+down` で現在行または選択ブロックを上下に移動し、`ctrl+/` で現在の言語に応じた行コメントを切り替えます。`ctrl+shift+alt+down` で行を下方向に複製します。undo 履歴は時間間隔と編集種別でトランザクションをまとめるため、1 回の `ctrl+z` でコメント付与全体を取り消せます。

![行移動、コメント切り替え、undo、行複製](img/editing.svg)

| キー | コマンド |
| --- | --- |
| `alt+up` / `alt+down` | `editor.action.moveLinesUpAction` / `editor.action.moveLinesDownAction` |
| `ctrl+shift+alt+up` / `ctrl+shift+alt+down` | `editor.action.copyLinesUpAction` / `editor.action.copyLinesDownAction` |
| `ctrl+shift+k` | `editor.action.deleteLines` |
| `ctrl+enter` / `ctrl+shift+enter` | `editor.action.insertLineAfter` / `editor.action.insertLineBefore` |
| `ctrl+/` | `editor.action.commentLine` |
| `ctrl+k ctrl+c` / `ctrl+k ctrl+u` | `editor.action.addCommentLine` / `editor.action.removeCommentLine` |
| `ctrl+shift+a` | `editor.action.blockComment` |
| `ctrl+]` / `ctrl+[` | `editor.action.indentLines` / `editor.action.outdentLines` |
| `ctrl+k ctrl+x` | `editor.action.trimTrailingWhitespace` |
| コマンドパレット | `editor.action.joinLines` |
| コマンドパレット | `editor.action.sortLinesAscending` / `editor.action.sortLinesDescending` |
| コマンドパレット | `editor.action.transformToUppercase` / `editor.action.transformToLowercase` |
| コマンドパレット | `editor.action.duplicateSelection` |
| コマンドパレット | `editor.action.indentationToSpaces` / `editor.action.indentationToTabs` |
| コマンドパレット | `workbench.action.editor.changeEOL` |

コメント操作は両方向で冪等です。`ctrl+k ctrl+c` は既にコメント化された行を二重にコメント化せず、一部のみコメント化された選択範囲は全体を一括でコメント化します。空行はスキップされ、コメント記号は列 0 ではなくインデントの直後に挿入されます。

`files.trimTrailingWhitespace: true` を設定すると、ファイル保存時 (`ctrl+s`、Save As、Save All、自動保存) に行末の半角空白とタブを自動削除します。`workbench.action.editor.changeEOL` は改行コードを `LF` と `CRLF` の間で切り替え、`CRLF` の場合は status bar に `CRLF` を表示します。

### ブロックコメント

`ctrl+shift+a` は選択範囲をブロックコメント記号で囲みます。再実行すると付与した記号を除去します（記号が選択範囲の内側にある場合と直外にある場合の双方を認識します）。未選択時は空のブロックコメントを挿入して中央にカーソルを置きます。

![2 行のブロックコメント化、解除、空ブロックコメントの挿入](img/block-comment.svg)

| 言語 | 区切り記号 |
| --- | --- |
| Rust, TypeScript, JavaScript, Go, C, C++, C#, Java, Scala, Nix, CSS, JSONC, SQL | `/*` `*/` |
| HTML, XML, Markdown | `<!--` `-->` |
| Lua | `--[[` `]]` |
| Python | `"""` `"""` |

HTML、XML、Markdown は[内蔵 lexer](highlighting.md) の着色対象外ですが、区切り記号のみで動作するためブロックコメントに対応しています。Shell、YAML、TOML、Makefile、Dockerfile、Zig、JSON には言語仕様上のブロックコメントが存在しません。Ruby の `=begin` / `=end` は行頭単独配置が必須であり行途中での囲みコメントが構文エラーになるため除外しています。Python の `"""` は厳密には文字列リテラルですが、VS Code と同様に文の位置で囲み無効化として機能します。

## 自動インデント

`editor.autoIndent` は改行時に前行のインデントを引き継ぎ、開き括弧と閉じ括弧の間で改行した際にブロックを展開します。

![波括弧入力後の Enter によるブロック展開](img/auto-indent.svg)

| `editor.autoIndent` | `enter` 時の動作 |
| --- | --- |
| `none` | 列 0 から開始 |
| `keep` | 前行のインデントを維持 |
| `brackets` (既定) | 前行のインデントを維持し、開き括弧直後では 1 段深くする |

`advanced` および `full` は `brackets` として解決されます（言語別の正規表現 `indentationRules` は読み込まないため）。`{|}` の状態で `enter` を押すと、閉じ括弧が外側のインデントで次行へ送られ、カーソルは 1 段深い中央行に配置されます。行頭インデントの途中で改行した場合はカーソルより左側の空白のみを引き継ぎます。

### 自動挿入インデントの整理

`editor.trimAutoWhitespace`（既定 `true`）は、自動インデントされた行に何も入力せず離れた場合にその空白を除去し、空行に末尾空白が残るのを防ぎます。

![Enter 2 回押下時に空行の自動インデントが除去される動作](img/trim-auto-whitespace.svg)

削除対象になるのは `deco` が自動挿入した空白のみであり、手動入力した空白や一度文字を入力した行は削除されません。削除前にバッファ上の行内容が挿入時点の空白と完全一致するかを検証し、次の編集操作と同一トランザクションに含めるため、1 回の `ctrl+z` でまとめて元に戻ります。

## 端末制御文字と双方向文字の無害化

ターミナルエミュレータは出力された制御シーケンスを解釈します。たとえばファイル内の `\x1b[31m` は以降の表示色を変え、`\x1b]52;c;…\x07` (OSC 52) は対応端末のシステムクリップボードを書き換えます。

`deco` は制御文字を生バイトとして端末に出力せず、すべて幅 1 列の Unicode Control Pictures（ESC は `␛`、BEL は `␇`、DEL は `␡` など）または空白に置換します。この無害化は本文描画だけでなく、タブバーや status bar のファイル名、検索結果行、起動時の設定エラー出力、`deco --print-config` の出力すべてに適用されます。

| `editor.renderControlCharacters` | 描画内容 |
| --- | --- |
| `true` (既定) | `editorWhitespace.foreground` 色で代替グリフを描画 |
| `false` | 同じ幅の空白を描画 |

### 双方向制御文字 (Trojan Source 対策) と不可視文字

<a id="combining-marks-and-other-clusters"></a>

`U+202E` などの Unicode 双方向制御文字（`U+202A`–`U+202E`、`U+2066`–`U+2069`、`U+200E`、`U+200F`、`U+061C`）は表示上の文字順序とコンパイラが解釈する論理順序を乖離させます（CVE-2021-42574 / Trojan Source）。`deco` は `editor.renderControlCharacters` の設定値にかかわらず、これらを `editorUnicodeHighlight.border`（未定義時は `editorWarning.foreground`）色の `␦` (`U+2426`) として描画し、生文字を送出しません。

ゼロ幅空白 (`U+200B`)、単独の ZWNJ/ZWJ (`U+200C`/`U+200D`)、単語結合子 (`U+2060`–`U+2064`)、行中 BOM (`U+FEFF`)、ソフトハイフン (`U+00AD`)、`U+180E` は `editor.unicodeHighlight.invisibleCharacters`（既定 `true`）に従って `␦` または空白 1 列で描画します。絵文字シーケンス内部の `U+200D` など書記素クラスタを構成する接合子はクラスタの一部として描画します。

テキスト幅とカーソル移動はすべて拡張書記素クラスタ (UAX #29) 単位で計算されます。結合アクセント付き文字、濁点分離仮名、ZWJ 結合絵文字は 1 文字として扱われ、東アジア全角文字および絵文字は 2 列、それ以外は 1 列に配置されます。なお、視覚類似文字 (`editor.unicodeHighlight.ambiguousCharacters`) の強調は未実装です。

## システムクリップボード連携

<a id="copy-and-paste-with-the-system-clipboard"></a>

TUI フロントエンドでは、`ctrl+c` および `ctrl+x` 実行時に内部クリップボードへの保持とあわせて OSC 52 シーケンス（コピー文字列を Base64 符号化したもの）を端末へ送出します。端末側が OSC 52 書き込みを許可していれば（kitty、foot、WezTerm、iTerm2、Windows Terminal、最新 xterm、`set -g set-clipboard on` 設定済みの tmux など）、SSH・コンテナ・WSL 越しのセッションでもローカル OS のクリップボードへコピーできます。

- `ctrl+v` は `deco` 内部クリップボードの内容を貼り付けます（OSC 52 によるクリップボード読み取りは多くの端末でセキュリティ上無効化されているため要求しません）。外部アプリケーションからコピーした文字列は端末側の貼り付け操作で入力してください。
- 1 MiB を超えるコピー、または `"deco.clipboard.osc52": false` 設定時は OSC 52 を送出せず `deco` 内部のみに保持します。
- GPU フロントエンドは現時点でシステムクリップボードと連携しておらず、エディタ内部クリップボードのみで動作します。

## 括弧の自動補完

<a id="auto-closing-brackets"></a>

`editor.autoClosingBrackets` は開き括弧や引用符の入力時に対応する閉じ記号を補完し、既存の閉じ記号の手前で同じ閉じ記号を入力した際に上書き通過 (type-over) します。

![括弧と引用符の自動補完および閉じ記号の上書き通過](img/auto-closing-brackets.svg)

| `editor.autoClosingBrackets` | 自動補完を行う位置 |
| --- | --- |
| `never` | 補完しない |
| `languageDefined` (既定) | カーソル直後が空白、行末、または `;:.,=}])>` のいずれかの場合 |
| `beforeWhitespace` | カーソル直後が空白または行末の場合のみ |
| `always` | 常に補完する |

言語ごとの対定義は以下の例外を持ちます。

- **Rust・Nix**: `'` は Rust のライフタイム (`&'a str`) や Nix の識別子サフィックス (`pkgs'`) および `''` 複数行文字列で単独または 2 連で使用されるため、`'` の単体自動閉じを行いません。
- **Markdown・HTML・XML**: 英文中のアポストロフィ入力を妨げないよう `'` の自動閉じを行いません。
- **TypeScript・JavaScript**: テンプレートリテラル用のバッククォート `` ` `` を追加で補完します。

### 選択範囲の自動囲み・対削除・対応括弧ジャンプ

- **`editor.autoSurround`**: テキストを選択した状態で開き括弧または引用符を入力すると、選択範囲を置換せず対応する記号対で囲みます。設定値は `"languageDefined"`（既定：括弧と引用符の双方）、`"quotes"`（引用符のみ）、`"brackets"`（括弧のみ）、`"never"`（囲まず通常の置換入力）に対応しています。
- **`editor.autoClosingDelete`**: 開き記号と閉じ記号が隣接した空の対（`(|)` や `"|"`）の中で `backspace` を押した際、閉じ記号も同時に削除します。設定値は `"auto"` / `"always"`（既定は `"auto"` で対を同時削除）および `"never"`（開き記号のみ削除）に対応しています。
- **対応括弧への移動と選択**: `ctrl+shift+\` (`editor.action.jumpToBracket`) はカーソル直下・直前の括弧に対応する括弧（またはカーソルを囲む最も内側の括弧対）へジャンプします。`editor.action.selectToBracket` は対応する括弧対の両端を含む範囲を選択します。いずれも文字列リテラルやコメント内部の括弧記号をスキップして対応関係を解決します。

## マルチカーソル

`ctrl+d` は未選択時にカーソル下の単語を選択し、以降の押下で同じ単語の次の出現位置にカーソルを追加します（大文字・小文字を区別し、ファイル末尾から先頭へ折り返します）。最初から選択範囲がある場合は単語境界を問わず選択文字列そのものを検索します。

![単語選択と次の一致箇所へのカーソル追加・同時入力](img/multi-cursor.svg)

| キー / 操作 | コマンド | 動作 |
| --- | --- | --- |
| `ctrl+d` | `editor.action.addSelectionToNextFindMatch` | 単語選択後、次の一致箇所にカーソルを追加 |
| `ctrl+shift+l` | `editor.action.selectHighlights` | すべての一致箇所に一括でカーソルを配置 |
| `ctrl+k ctrl+d` | `editor.action.moveSelectionToNextFindMatch` | 現在の一致箇所をスキップして次へ移動 |
| `ctrl+alt+up` / `ctrl+alt+down` | `editor.action.insertCursorAbove` / `editor.action.insertCursorBelow` | 上下の行にカーソルを追加 |
| `alt+click` | — | クリック位置にカーソルを追加（既存カーソル位置なら解除） |
| `escape` | `removeSecondaryCursors` | 単一カーソルに戻す |

## 折り返し表示 (Word Wrap)

<a id="word-wrap"></a>

`editor.wordWrap` は長い行を画面右端で切り捨てずに折り返して表示します。`alt+z` (`editor.action.toggleWordWrap`) で現在のタブの折り返しを切り替えます（設定ファイルは書き換えず、再度押すと `[language]` 上書きを含む元の設定値に戻ります）。

![折り返しの有効化と表示行単位のカーソル移動](img/word-wrap.svg)

| `editor.wordWrap` | 折り返し位置 |
| --- | --- |
| `"off"` (既定) | 折り返さない |
| `"on"` | エディタ領域の幅 |
| `"wordWrapColumn"` | `editor.wordWrapColumn` で指定した列 |
| `"bounded"` | エディタ幅と `editor.wordWrapColumn` の狭い方 |

折り返しは行頭インデントを除いた空白の直後を優先し、空白を含まない長い文字列や日本語などの CJK テキストは表示幅の境界で折り返します（Unicode UAX #14 の行頭・行末禁則テーブルは外部依存を増やさないため含めていません）。折り返し有効時、`up` / `down` / `home` / `end` は論理行ではなく画面上の表示行単位で移動します。スクロール位置は「論理行番号＋行内オフセット」で保持するため、折り返しと描画の計算量は常にウィンドウの高さに比例します。

継続行のインデント量は `editor.wrappingIndent`（`none`、`same`［既定］、`indent`、`deepIndent`）で制御します。継続行インデントが画面幅の半分を超える場合は可読性確保のためインデントを省略します。

![same、none、deepIndent の各継続行インデント表示](img/wrapping-indent.svg)

## UTF-16 座標系と rope バッファ

`deco` 内部の文字位置はすべて LSP および `vscode.Position` と同一の「0 始まりの行番号＋UTF-16 コード単位オフセット」で表現します。これにより LSP サーバとの通信時に座標変換が不要となり、サロゲートペア文字でもカーソル移動・削除の整合性が保たれます。テキスト本体は rope データ構造に格納し、各編集は逆操作 (`Transaction`) として undo 履歴に記録されるため、巨大ファイルでもドキュメント全体の複製を行わずに高速な編集・undo が可能です。
