# ファイルツリー

![side bar を開き、src/parse を展開して enter でファイルを開く動作](img/file-tree.svg)

workspace のディレクトリツリーは [side bar](chrome.md) 内に表示されます。`ctrl+b` で表示を切り替え、`ctrl+shift+e` でキーボードフォーカスをツリーへ移します。`deco --workspace <DIR>` でディレクトリのみを指定して起動した場合も、そのディレクトリをルートとして開きます。起動後にローカルセッションの作業フォルダを切り替える場合は `ctrl+k ctrl+o` (`workbench.action.files.openFolder`) を使用します。

| キー | コマンド | 動作 |
| --- | --- | --- |
| `ctrl+b` | `workbench.action.toggleSidebarVisibility` | side bar の表示切り替え |
| `ctrl+shift+e` | `workbench.files.action.focusFilesExplorer` | ファイルツリーを表示してフォーカス |
| `↑` / `↓` | `list.focusUp` / `list.focusDown` | 選択行の上下移動 |
| `→` | `list.expand` | フォルダを展開、展開済みなら子要素へ移動 |
| `←` | `list.collapse` | フォルダを折りたたむ、または親フォルダへ移動 |
| `home` / `end` | `list.focusFirst` / `list.focusLast` | 先頭・末尾行へ移動 |
| `enter` | `list.select` | ファイルを開いてエディタへフォーカス移動（フォルダは開閉） |
| `space` | `filesExplorer.openFilePreserveFocus` | フォーカスをツリーに残したまま preview 表示 |
| `escape` | `workbench.action.focusActiveEditorGroup` | エディタ本文へフォーカスを戻す |
| `ctrl+n` | `explorer.newFile` | 新規ファイル作成 |
| `ctrl+shift+n` | `explorer.newFolder` | 新規フォルダ作成 |
| `F2` | `renameFile` | ファイルまたはフォルダの改名 |
| `delete` | `deleteFile` | ファイルまたはフォルダの削除（要 `y` 確認） |
| `ctrl+z` | `undo` | ツリー操作専用の undo |
| コマンドパレット | `revealInExplorer` | 現在編集中のファイルをツリー上で展開・選択 |

ツリーから `enter`・`space`・シングルクリックで開いたファイルは既定で [preview タブ](tabs.md#previews)として開くため、`↓` と `space` でタブを増やさずに複数ファイルを順に見渡せます。ダブルクリックでは通常の固定タブとして開き、フォーカスもエディタへ移ります。

## 大規模 workspace での計算量

workspace を開く際の初期読み取りはルート直下の `read_dir` 1 回のみです。サブディレクトリは実際に展開された時点で初めて読み取られるため、走査コストは workspace 全体のファイル数ではなく展開済みの表示行数にのみ比例します。`revealInExplorer` も対象ファイルに至る親ディレクトリだけを 1 階層ずつ読み取ります。

`files.exclude` の glob パターンおよび固定除外ディレクトリ（`.git`、`node_modules`、`target` など）は Quick Open (`ctrl+p`) と共通の規則で除外されます。また、コア層 (`deco-editor`) はファイルシステムを直接触らずフロントエンドにディレクトリ一覧を要求する設計のため、ローカルの `std::fs` でも[リモート接続](remote.md)の `fs.dir` でも同一のモデルで動作します。

## ファイル・フォルダの作成・改名・削除

![新規ファイル作成、入力、改名、およびツリー undo の動作](img/file-mutations.svg)

`sideBarFocus` コンテキストキーにより、ツリーにフォーカスがある間は `ctrl+n` がファイル作成、`F2` がファイル改名、`delete` がファイル削除、`ctrl+z` がツリー操作の undo として動作します。

- **新規作成 (`ctrl+n` / `ctrl+shift+n`)**: 選択中フォルダ内（ファイル選択時はその親ディレクトリ）に作成します。新規ファイルは直ちにエディタで開かれて入力可能になります。
- **改名 (`F2`)**: 開いているファイルやディレクトリを改名すると、対応するすべてのタブのパス、拡張子に応じた言語設定、LSP 接続先も自動的に追従し、未保存テキストと編集 undo 履歴は維持されます。大文字・小文字のみの変更もケース非依存ファイルシステム上で正しく処理されます。
- **削除 (`delete`)**: ゴミ箱移動 (`files.enableTrash`) を行わず直接削除するため、`delete lexer.rs? this cannot be undone` のプロンプトに対して明示的に `y` を入力して `enter` を押した場合のみ実行します（空のまま `enter` を押しても削除されません）。開いているファイルを削除した場合、タブを勝手に閉じずパスを切り離した未保存バッファとして残すため、内容を別名保存できます。

### ツリー専用の undo と安全性検査

ツリー上の `ctrl+z` はテキスト編集の undo とは独立したスタックを持ち、作成と改名を逆操作で取り消します。

- **外部変更の検出**: 作成・改名完了時に対象のサイズと更新時刻を記録し、undo 実行時に別ファイルへ置き換わっていたり作成後に内容が書き込まれていたりする場合は誤削除・誤移動を防ぐため undo を拒否します。
- **workspace 境界と symlink の検査**: 操作対象パスだけでなく親ディレクトリの正規化パスが workspace 内に収まっているかを検証し、symlink を介した workspace 外への書き込みやリンク先の誤削除を防ぎます。また、ツリー表示時点のエントリ種別（ファイルかディレクトリか）を実行時に再確認し、ファイルがディレクトリに置き換わっていた場合の再帰削除などを拒否します。
- **リモート接続での操作**: リモートサーバ側の `fs.change` (`deco_remote::file_ops`) がローカルと同じ上書き禁止・境界検査を実行します。

## 現在の制約

<a id="not-built-yet"></a>

- **定期ポーリングによる更新検知**: ローカルセッションではツリー表示中に 2 秒間隔で展開済みディレクトリ（1 パス最大 64 件ずつ巡回）を再読込して外部変更を反映します。OS 固有のファイルシステム watcher およびリモートツリーの自動ポーリングは未実装です。
- **ドラッグ移動と複数 workspace 同時保持**: マウスドラッグによる別フォルダへのファイル移動（改名はパスではなく単一の名前のみ受付）、および複数 workspace を同時に開いた状態での切り替えは未実装です（単一 workspace ルートの動的切り替え `ctrl+k ctrl+o` は実装済みです）。
