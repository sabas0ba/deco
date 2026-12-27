# リモート開発

SSH、WSL、およびコンテナ上のファイルをローカルの TUI または GUI フロントエンドから直接開いて編集・保存し、接続先マシン上で LSP・Git・統合ターミナル・全文検索を実行できます（拡張機能ホストのみローカル実行）。

## 基本的な使い方

```console
$ deco --remote ssh-remote+myhost --workspace /home/u/project src/main.rs
```

接続先で `deco --server --stdio --workspace /home/u/project` を起動し、以降のファイル読み書き (`ctrl+s`)、Quick Open (`ctrl+p`)、ファイルツリー操作（新規作成・改名・削除）、全文検索・横断置換 (`ctrl+shift+f` / `ctrl+shift+h`)、LSP、Git (`ctrl+shift+g`)、統合ターミナル (`` ctrl+` ``) をすべてリモート側の workspace 上で実行します。`Save As` (`ctrl+shift+s`) や `Revert` もリモート workspace 内の相対パスとして処理され、指定ディレクトリ外へのアクセスはサーバ側で拒否されます。一時的な通信切断で保存に失敗した場合もエディタは終了せずバッファを未保存状態で保持するため、再試行が可能です。

### 対応 Authority 一覧

VS Code の `vscode-remote://` と同じ表記を解釈します。すべての transport コマンド（`ssh`、`wsl.exe`、`docker exec`）はシェル文字列ではなく引数ベクタとして組み立てられます。

| Authority 表記 | 接続先 |
| --- | --- |
| `ssh-remote+myhost` / `ssh-remote+myhost:2222` | `~/.ssh/config` のホスト名、`user@host`、ポート指定付き SSH 接続（リモート側は POSIX 互換ログインシェルが必要） |
| `wsl+Ubuntu` / `wsl+` | 指定名または既定の WSL ディストリビューション |
| `dev-container+<id>` / `attached-container+<id>` | 実行中のコンテナ (`docker exec`) |

## リモートへの `deco` バイナリ配備

接続先の `PATH` 上に同じバージョンの `deco` があれば追加フラグは不要です。非標準パスにある場合は `--remote-server-path ~/.deco/bin/deco` で場所を指定できます。

リモートに `deco` が未導入の場合、**明示的にフラグを指定したときのみ**バイナリを `$HOME/.deco/bin/deco`（または `--remote-server-path`）へ配置します。接続しただけで無断インストールすることはありません。

```console
$ deco --remote ssh-remote+myhost --remote-install src/main.rs
```

- **同一プラットフォーム間 (`--remote-install`)**: ネットワーク通信を行わず、手元で実行中の `deco` バイナリを転送します。OS・アーキテクチャが異なる場合は送信前に検出して拒否します。
- **異種プラットフォーム間 (`--remote-install-download`)**:

<a id="when-the-remote-is-another-platform"></a>

```console
$ deco --remote ssh-remote+buildbox --remote-install-download src/main.rs
```

macOS から Linux サーバへ接続する場合など、プラットフォームが異なるときは `--remote-install-download` を明示することで、対応する GitHub Release の `SHA256SUMS` とアーカイブを取得し、`deco` 内部の SHA-256 実装でハッシュ一致を検証したうえでバイナリメンバのみを取り出して転送します。配置時は一時ファイル `deco.incoming` への書き込み・`--version` 応答検証・アトミック rename の順で行うため、非 `deco` ファイルの上書きや破損バイナリの配置を防ぎます。

## リモートマシン固有の設定 (`machine-settings.json`)

<a id="settings-that-belong-to-the-machine"></a>

接続先マシンの `~/.config/deco/machine-settings.json` は `settings.read` メソッド（パス引数を取らない固定参照）で取得され、設定階層の `Remote` スコープ（`User` より上、`Workspace` より下）に読み込まれます。

**信頼境界の扱い**: 共有マシン上のファイルでありうるため、クローンしたリポジトリの `.vscode/settings.json` と同じ非信頼レイヤとして扱います。表示設定（`editor.tabSize` 等）は適用されますが、`deco.lsp.servers` や `deco.extensions.sandbox` などのプログラム実行・隔離設定は拒否して警告を記録します。`--clean` 指定時は読み込まれません。

## リモートでの LSP・Git・全文検索・拡張機能

- **LSP**: ローカルのユーザー設定にある `deco.lsp.servers` のコマンドを transport でラップしてリモート上で起動し、リモート絶対パス URI とセッション内の相対パスを相互変換します。
- **Git**: ファイル操作用の接続とは独立した 2 本目のサーバ接続と専用ワーカーでリモートの `git` を実行するため、重い `git status` や commit hook がエディタ描画やファイル読み取りをブロックしません。
- **全文検索**: リモートサーバ上で上限（最大 500 件・1 ファイル 1 MiB）付き検索を実行し、クライアント側で `files.exclude` を適用します。
- **拡張機能**: 拡張機能ホストのコンテナはローカルマシン上で動作しますが、`vscode.workspace.fs` および `workspace.applyEdit` の要求はリモート接続経由で中継されるため、ローカルの同名ファイルではなく編集中のリモート workspace を安全に読み書きします。

## ポート転送 (`--forward`) と統合ターミナル

<a id="the-integrated-terminal"></a>

```console
$ deco --remote ssh-remote+myhost --forward 3000 src/main.rs
$ deco --remote ssh-remote+myhost --forward 8080:3000 src/main.rs
```

`ssh -L` に依存せずリモート側の `deco --forward-to 127.0.0.1:3000 --stdio` をトンネルとして使用するため、SSH だけでなく `docker exec` や WSL でも同じ仕組みでポート転送が機能します。SSH ではパーミッション `0700` の専用ディレクトリ（`$XDG_RUNTIME_DIR/deco` または `~/.ssh/deco`）に `ControlPath` ソケットを作成して接続を多重化します。

**両端ともループバックに限定**: リモート側の `--forward-to` は名前解決後の全アドレスがループバックであることを検証して外部ネットワークへの踏み台化を拒否し、ローカル側のリスナも `127.0.0.1` のみにバインドします（同一ローカルマシン上の他ユーザーアカウントからはループバック接続が可能である点に留意してください）。

統合ターミナル (`` ctrl+` ``) は同様に `deco --pty --workspace DIR --stdio` を起動し、最大 1 MiB 上限のバイナリフレームでキー入力・リサイズ・端末出力を双方向中継します。

## 単一ディレクトリへの厳格な閉じ込め (Confinement)

<a id="one-directory-and-no-way-out-of-it"></a>

`deco --server` は `--workspace` で指定されたディレクトリを正準化 (`canonicalize`) したうえで、すべての読み書きおよび Git 操作のパスがその配下に収まることを検証します。

- workspace 外を指す symlink や、前方文字列だけが一致する兄弟ディレクトリ（`/srv/project` に対する `/srv/project-secrets`）はすべて名前付きエラーで拒否されます。
- リポジトリルートや `.git` 管理ディレクトリ（linked worktree の共通 `.git` を含む）が workspace の外にある場合も、権限範囲を勝手に親ディレクトリへ広げず SCM 操作を拒否します。
- 非 UTF-8 ファイルは文字化け上書きによる破損を防ぐためオープン時に拒否します。
