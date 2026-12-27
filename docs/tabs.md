# タブと分割

`deco` は 1 つのドキュメントを 1 つのタブで保持します。2 つ以上のドキュメントが開いているときにタブバーを表示します。

![2 つ目のファイルを開き、タブを切り替え、未保存警告を確認して閉じる動作](img/tabs.svg)

| キー / 操作 | コマンド |
| --- | --- |
| `ctrl+tab` | `workbench.action.nextEditor` |
| `ctrl+shift+tab` | `workbench.action.previousEditor` |
| `ctrl+w` / タブの中クリック | `workbench.action.closeActiveEditor` |
| `ctrl+n` | `workbench.action.files.newUntitledFile` |
| `ctrl+k enter` | `workbench.action.keepEditor` |
| コマンドパレット | `workbench.action.closeOtherEditors` |
| コマンドパレット | `workbench.action.closeSavedEditors` |
| コマンドパレット | `workbench.action.closeAllEditors` |
| コマンドパレット | `copyFilePath` / `copyRelativeFilePath` |

`deco a.rs b.rs c.rs` のように複数ファイルを指定して起動すると、それぞれを別タブで開いたうえで先頭のファイルにフォーカスします。`-g a.rs:10:4` のように行・列を指定して開くことも可能です。

## 各タブが保持する状態

各タブは非アクティブの間も自身のテキストバッファ、**undo 履歴**、カーソル位置、スクロール位置、シンタックスハイライト状態、LSP **診断情報**、およびファイル内検索バーの表示状態と一致箇所を独立して保持します。検索文字列そのものは VS Code と同様にタブ間で共有されるため、別タブで `ctrl+f` や `F3` を押すと直前の検索語をそのまま検索できます。

## タブ管理の規則

- **同一パスの重複オープン防止**: 既に開いているファイルを再度開くと、新規タブを作らず既存タブに切り替えます（`.` や `..` を正規化して比較します。コア層はファイルシステムを持たないため symlink の実体解決は行いません）。同じファイルを 2 箇所に並べて表示したい場合は [`ctrl+\` による画面分割](#画面分割)を使用します。
- **未保存タブの保護**: 未保存の変更があるタブで `ctrl+w`（または `closeOtherEditors` / `closeAllEditors` / 中クリック）を実行するとクローズを拒否し、対象ファイル名を status bar に通知します。変更を破棄して閉じる場合はコマンドパレットの `Revert and Close Editor` を使用します。
- **最後のタブを閉じた場合**: 空の Untitled ドキュメントが 1 つ残ります。
- **初期 Untitled タブの置換**: 未編集・未命名の空タブが表示されている状態でファイルを開くと、空タブを残さずそのタブを置き換えます。

## Preview タブ

<a id="previews"></a>

`workbench.editor.enablePreview`（既定 `true`）が有効な場合、[ファイルツリー](files.md)でシングルクリック、`enter`、または `space` により開いたファイルは **preview タブ**（タブ名が斜体表示）になります。preview タブのままファイルツリーで別のファイルを開くと、タブを増やさずそのタブを置き換えます。以下のいずれかの操作を行うと通常のタブに昇格し、以降は置き換えられなくなります。

- テキストを編集する
- `ctrl+k enter` (`workbench.action.keepEditor`) を実行する
- ファイルツリーのダブルクリックや Quick Open (`ctrl+p`) など preview 以外の経路で開き直す

## LSP との連動

タブを切り替えると LSP サーバへ `didClose` / `didOpen` が送出され、言語が異なる場合は対応する言語サーバへ切り替わります。定義ジャンプ (`F12`) が別ファイルを指す場合は新規タブ（既に開いていればそのタブ）で開くため、編集中の未保存タブを保存せずにジャンプできます。

## 保存・一括保存・別名保存

`ctrl+k s` (`workbench.action.files.saveAll`) は未保存の変更を持つすべての名前付きタブを一括保存し、保存件数を報告します。各タブは自身の言語別設定（`files.insertFinalNewline` や `files.trimTrailingWhitespace` など）に従って書き込まれ、書き込みに失敗したタブのみ未保存状態のまま残ります。

![2 つのタブを編集して ctrl+k s で一括保存する動作](img/save-all.svg)

`ctrl+shift+s` (`workbench.action.files.saveAs`)、または Untitled タブでの `ctrl+s` は保存先パスの入力プロンプトを開きます。相対パスは workspace ルート基準で解決され、先頭の `~` はホームディレクトリに展開されます。新しい拡張子で保存すると言語判定とハイライトが自動的に更新されます。

![notes.txt を Cargo.toml として別名保存し TOML ハイライトへ切り替わる動作](img/save-as.svg)

| キー | コマンド |
| --- | --- |
| `ctrl+s` | `workbench.action.files.save` |
| `ctrl+k s` | `workbench.action.files.saveAll` |
| `ctrl+shift+s` | `workbench.action.files.saveAs` |

## 変更の破棄 (Revert)

<a id="throwing-changes-away"></a>

コマンドパレットの `Revert File` (`workbench.action.files.revert`) はディスクからファイルを再読み込みし、`Revert and Close Editor` は再読み込み後にタブを閉じます。再読み込みも 1 つの undo ステップとして記録されるため、誤って実行した場合でも `ctrl+z` で元のバッファ内容を復元できます。読み取りに失敗した場合は未保存の編集内容を保持します。Untitled タブに対する Revert はバッファを空に戻します。

## 外部プログラムによるファイル変更の検知

<a id="files-changed-by-other-programs"></a>

ローカルセッションでは TUI / GUI ともにアイドル中およそ 1 秒間隔で開いているファイルの更新時刻とサイズを確認し、変化があれば内容を読み取って比較します（リモートセッションは対象外）。

- **未編集のタブ**: 新しい内容を自動的に読み込み、1 ステップの undo 履歴として記録します。
- **未保存の編集があるタブ**: バッファを上書きせず status bar で外部変更を通知します。その状態で `ctrl+s` を押すと 1 回目は上書きを拒否して警告し、続けてもう一度 `ctrl+s` を押した場合のみ上書き保存します（自動保存や `Save All` が無断で上書きすることはありません）。

## 未保存変更がある状態での終了確認

未保存のタブが残っている状態で `ctrl+q` を押すと、1 回目は終了を拒否して対象タブの一覧を表示します（例: `2 tabs have unsaved changes: a.txt, b.rs`）。直後のキー入力でもう一度 `ctrl+q` を押すと保存せず終了します。間に別のキーを押した場合は終了確認状態が解除されます。

## 画面分割

<a id="splitting"></a>

`ctrl+\` (`workbench.action.splitEditor`) はアクティブなドキュメントの 2 つ目のビューを横に並べて開き、`ctrl+1` / `ctrl+2` でフォーカスを切り替えます。

![画面分割、片側のスクロール、編集の同期、分割解除](img/split.svg)

両グループは **1 つのバッファと undo 履歴を共有する 2 つのビュー**であり、片方での編集は即座にもう片方へ反映されますが、**カーソル位置とスクロール位置はグループごとに独立**しています。分割中に `ctrl+w` を押すと、タブを閉じる前にまず 2 つ目のグループを閉じて単一表示に戻ります。

| キー | コマンド |
| --- | --- |
| `ctrl+\` | `workbench.action.splitEditor` |
| `ctrl+1` / `ctrl+2` | `workbench.action.focusFirstEditorGroup` / `workbench.action.focusSecondEditorGroup` |

現時点ではセッション全体で 1 つのタブリストを共有しているため、左右のグループに異なるファイルを同時表示する構成や 3 分割以上には対応していません。また、タブのドラッグ並び替えは未実装です。
