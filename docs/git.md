# Git 連携

![status bar の branch 表示が入力中は変化せず、保存と新規ファイル作成で更新される動作](img/git-status.svg)

`deco` は libgit2 等の外部ライブラリをリンクせず、VS Code と同様に `git` コマンドを直接実行して出力を解析します。**status bar での branch・変更件数表示**、**編集バッファに即応する gutter 差分記号**、**side-by-side diff と stage / unstage / discard / commit / ローカル branch 切替を備えた Source Control ビュー**を実装しています。

```text
main ±2 ↑2
```

件数が 0 の項目は省略されます。

| 表示 | 意味 |
| --- | --- |
| `main` | 現在の branch 名（detached `HEAD` 時は 7 文字の commit ID） |
| `±2` | `HEAD` と差異があるファイル数（staged / unstaged / untracked をファイル単位で集計） |
| `↑2 ↓1` | upstream branch に対する未 push / 未 pull の commit 数 |
| `!1` | マージ競合が発生しているファイル数 |

## 変更行の gutter 記号

![コミット済みファイルを編集した際に 3 種類の gutter 記号が即座に更新される動作](img/git-gutter.svg)

| 記号 | 意味 | テーマ色キー |
| --- | --- | --- |
| `┃` (太線) | `HEAD` に存在しない追加行 | `editorGutter.addedBackground` |
| `│` (細線) | `HEAD` から内容が変更された行 | `editorGutter.modifiedBackground` |
| `▔` (上端線) | この行の直前にあった行が削除された位置 | `editorGutter.deletedBackground` |

色覚特性に依存せず追加行と変更行を判別できるよう、色だけでなく線の太さを変えています。

`HEAD` 時点のテキスト取得（commit ごとに 1 回のみ `git` プロセスで取得しキャッシュ）と、現在のバッファとの Myers 行差分計算（プロセス内の純粋計算）を分離しているため、1 文字入力するたびに `git` を起動することなく未保存の編集内容に対してリアルタイムに記号が追従します。別ターミナルで `git commit` が実行されて `HEAD` の commit ID が変わった場合はキャッシュを破棄して再取得します。

## Source Control ビューと side-by-side diff

<a id="the-source-control-view"></a>

![Source Control ビューを開き、2 つのファイルを stage して commit する動作](img/git-view.svg)

`ctrl+shift+g` (`workbench.view.scm`) で side bar に Source Control ビューを開いてフォーカスします。一覧は対処の優先順に **Merge Changes**、**Staged Changes**、**Changes**、**Untracked** の見出しで分類され、各行に Git の状態文字 (`M`, `A`, `D`, `R`, `U`, `?`) を表示します。stage 後にさらに編集されたファイルは Staged Changes と Changes の両方に表示されます。リスト並び替え後も選択カーソルは行番号ではなく同じファイルを追跡します。

ファイル行で `enter`（またはダブルクリック）を実行すると読み取り専用の **side-by-side diff** が開きます。Staged Changes 行は **HEAD ↔ Index**、Changes および Untracked 行は **Index ↔ Working Tree** を比較します。`ctrl+1` / `ctrl+2` で左右ペイン間を移動し、`ctrl+w` で元の編集タブに戻ります。

![変更行の side-by-side diff を開いて左右ペインを確認し閉じる動作](img/git-diff.svg)

### 対応コマンド

| コマンド | キー | 動作 |
| --- | --- | --- |
| `workbench.view.scm` | `ctrl+shift+g` | Source Control ビューを表示してフォーカス |
| `git.stage` | コマンドパレット | 選択中ファイルの作業ツリー変更を index に追加 |
| `git.stageAll` | コマンドパレット | すべての変更を index に追加 |
| `git.unstage` | コマンドパレット | 選択中ファイルを index から戻す |
| `git.unstageAll` | コマンドパレット | すべての staged 変更を index から戻す（初期 branch にも対応） |
| `git.clean` | コマンドパレット | `y` 確認後に選択中ファイルの未ステージ変更を破棄（untracked は削除） |
| `git.cleanAll` | コマンドパレット | `y` 確認後にすべての未ステージ変更・untracked ファイルを一括破棄（staged 変更は保持） |
| `git.commit` | `ctrl+enter` | メッセージ入力後に staged 変更を commit（`pre-commit` 等の Git hook を実行） |
| `git.checkout` | コマンドパレット | ローカル branch 一覧・影響事前確認のうえで branch を切替 |
| `git.refresh` | コマンドパレット | `git status` を再取得 |

### ブランチ切り替え (`git.checkout`)

![ローカル branch を選択し、事前検査を確認して切り替える動作](img/git-checkout.svg)

`git.checkout` はローカル branch の一覧を表示し、選択後に変更パス数および引き継がれる staged / unstaged / untracked 件数を事前集計して確認を求めます（既定選択肢は **Cancel**）。強制フラグ (`--force`) は付与しないため、作業ツリーが上書きされる状況では Git 側が切り替えを拒否します。また、エディタ上に未保存タブがある間やマージ競合中は事前に拒否します。切り替え成功後は開いている全クリーンタブを再読込し、旧 branch の undo 履歴を破棄します。

### 変更の破棄 (`git.clean` / `git.cleanAll`)

未ステージの変更や untracked ファイルは破棄すると Git から復元できないため、確認プロンプトで `y` を入力して `enter` を押した場合のみ実行されます。

- **変更された追跡ファイル**: staged 状態（未 stage なら `HEAD`）へ戻します。staged 済みの変更自体は破棄しません（破棄する場合は先に unstage します）。
- **untracked ファイル**: 作業ツリーから削除します（`.gitignore` 対象ファイルは削除しません）。
- **安全検査**: エディタ上に未保存の変更があるファイルやマージ競合ファイルが含まれる場合は事前に拒否します。また、確認プロンプト表示中に外部で `git add` や `git commit` が行われた場合の競合（TOCTOU）を防ぐため、実行直前に `git status` を再検証し、状態が変化していた場合は何も破棄せず中断します。パス指定には `--literal-pathspecs` を用いるため、`[k]eep.txt` のような glob 文字を含むファイル名も単一パスとして安全に扱われます。

### 対象外の操作

`push`、`pull`、`fetch` などのネットワーク操作は認証情報プロンプトの取り扱いを伴うため実装していません。

## 実行タイミング・リモート対応・プロセス呼び出し仕様

`git status` はキー入力ごとではなく、起動時・ファイル保存時・ツリーでのファイル作成 / 改名 / 削除時・Git 操作完了時に専用ワーカースレッド上で非同期実行されます。リモートセッションでは通常のファイル読み書き用接続とは別の SCM 専用接続を介してリモートマシン上の `git` を実行します（セキュリティ境界維持のため、リモート workspace がリポジトリのサブディレクトリである場合や `.git` 管理領域が workspace 外を指す linked worktree の場合は SCM 操作を拒否します）。

子プロセス起動時はシェルを介さず引数ベクタで `git status --porcelain=v2 --branch -z --untracked-files=all` および `--textconv` なしの `git show HEAD:<path>` を実行し、環境変数 `GIT_OPTIONAL_LOCKS=0`（他ターミナルでの `git commit` との index lock 競合防止）と `GIT_TERMINAL_PROMPT=0`（対話入力待ちによるハング防止）を設定します。

| 設定キー | 動作 |
| --- | --- |
| `git.enabled` | 既定 `true`。`false` にすると `git` プロセスの起動自体を停止し status bar 表示を消す |
| `git.path` | ローカルセッションで使用する `git` 実行ファイルパス（未指定時は `PATH` から検索） |
| `git.decorations.enabled` | 既定 `true`。`false` にすると gutter 差分記号の描画と `HEAD` テキスト取得を停止する |
