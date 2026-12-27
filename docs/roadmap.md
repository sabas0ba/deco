# ロードマップ

本ページでは、VS Code と比較して `deco` にまだ実装されていない機能、前提条件、および段階的な実装計画を記載します。

## 完了済み機能と未実装機能の整理

設定・keybindings・カラー theme の互換読み込み、rope ベースの編集、括弧ジャンプ・自動囲み (`autoSurround` / `autoClosingDelete`)・`alt+click` マルチカーソル、タブと画面分割、検索・正規表現・workspace 横断置換、23 言語のシンタックスハイライト、主要 LSP 機能 (`prepareRename`・`documentHighlight` 含む)、ユーザースニペットと Tab 補完、Zen Mode と GUI ズーム、Output ビュー (`ctrl+shift+u`)、設定ホットリロード、動的 workspace 切り替え (`ctrl+k ctrl+o`)、タスクランナー (`tasks.json`, `ctrl+shift+b`, 標準 problem matcher)、Git の個別・一括 stage / unstage / 確認付き discard (`git.cleanAll`) / commit / ローカル branch 切替、複数タブ対応の統合ターミナル、4 層隔離の拡張機能ホストと `chat.disableAIFeatures`、および SSH / コンテナ / WSL リモート編集は実装済みです（互換性一覧は[トップレベル README](https://github.com/sabas0ba/deco#vs-code-互換性一覧) を参照）。

主な未実装機能と依存関係は以下のとおりです。

| 未実装項目 | 前提条件・課題 |
| --- | --- |
| Git — `push` / `pull` / `fetch`（ローカル操作は[実装済み](git.md)） | 認証情報プロンプトを安全に扱う方式の策定 |
| 統合ターミナル — 横並び画面分割（複数ターミナルのタブ切替・中クリック終了は[実装済み](terminal.md)） | 追加依存なし |
| テストエクスプローラ UI（`tasks.json` の `test` タスク実行は[実装済み](terminal.md#タスクランナー連携-tasksjson)） | 拡張機能ホストの `vscode.tests` API と side bar Testing ビュー |
| 自己更新 (`deco --update`) | `cargo xtask dist` が生成する配布アーカイブと `SHA256SUMS` を利用 |
| AI 拡張 API — ghost text 描画、補完・チャットビュー（無効化設定 `chat.disableAIFeatures` は[実装済み](extensions.md)） | 拡張機能ホスト API、ghost text レンダラ、panel / side bar ビュー |
| デバッガ (Debug Adapter Protocol / `launch.json`) | panel ビュー群・ブレークポイント UI（最大規模の項目） |
| 同一プロセス内での複数 workspace 同時保持 (`deco.workspaces.*`、`openFolder` による動的切替は[実装済み](commands.md)) | 複数 `Session` / workspace を束ねる zipper 構造 |

実装にあたっては既存コードベースと同じ 2 原則を維持します。

1. **VS Code 識別子の厳密な維持**: VS Code に存在するコマンド・設定・コンテキストキーには `deco.*` の別名を作らず同一の識別子を使用する。
2. **未実装キーの明示通知**: 既定キーマップ上の未実装コマンドは無反応にせず、どの機能が未実装かを status bar に報告する。

## Git（ネットワーク操作）

ローカルリポジトリおよびリモートセッション上での status・gutter 差分・side-by-side diff・stage / unstage (`git.unstageAll` 含む)・確認付き discard (`git.clean` / `git.cleanAll`)・commit・ローカル branch 切替は完了しています。残る `push`、`pull`、`fetch` は SSH 鍵パスフレーズや HTTPS トークン等の認証プロンプト設計を定めた後に実装します。

## 統合ターミナルの横並び分割表示

`deco-term` による複数シェルインスタンスの保持、panel ヘッダでのタブ一覧描画・クリック切り替え・中クリック終了、`ctrl+pagedown` / `ctrl+pageup` 切り替え、およびリモート PTY 中継は完了しています。残作業は panel 内での横並び分割レイアウトの追加です。

## テストエクスプローラ UI

`.deco/tasks.json` / `.vscode/tasks.json` の読み込み、統合ターミナルでの `build` / `test` タスク実行 (`ctrl+shift+b`、`workbench.action.tasks.test`、`workbench.action.tasks.runTask`)、`${workspaceFolder}` 等の変数展開、および `$rustc` / `$tsc` / `$gcc` / `$go` problem matcher による診断・Problems ビュー連携は完了しています。次の段階として、拡張機能ホストの `vscode` API shim に capability broker 管理下の `vscode.tests` API を追加し、side bar の Testing ビューと gutter 結果表示を接続します。

## 自己更新 (`deco --update`)

自動バックグラウンド更新は行わず、明示的な `deco --update`（および確認のみの `--update --check-only`）実行時のみ GitHub Releases の最新タグを確認し、`SHA256SUMS` を検証したうえで同一ディレクトリへのステージングとアトミック置換を行います。Nix やシステムパッケージマネージャ管理下の読み取り専用パスに配置されている場合は直接書き換えを拒否し、パッケージマネージャ側の更新手順を案内します。

## AI 機能とエージェント連携

<a id="agent-integration"></a>

コア本体には特定の AI ベンダ実装を組み込まず、拡張機能と capability broker を通じたオプトイン構成とします。

- **実装済み**: `chat.disableAIFeatures` 設定およびマニフェスト上の AI 宣言 (`deco.ai` / VS Code AI contributions) 判定によるコマンド非表示と起動遮断。また、統合ターミナル上での外部 CLI エージェント実行と、1 秒間隔の外部ファイル変更検知・自動リロードおよび Git gutter 差分表示は既に動作します。
- **今後の段階**:
  1. TUI / GUI 共通の ghost text（インライン候補）描画
  2. capability broker 経由の `InlineCompletionItemProvider` およびネットワーク接続先ホスト (`{"capability": "network", "host": "..."}`) の明示許可
  3. セッション単位の権限付与・監査ログ、[`WorkspaceEdit`](#the-gaps-behind-the-features) を用いた単一 undo 可能なエージェント編集適用、および各サーバ・ツールを capability として管理するローカル stdio MCP 連携

## デバッガ (DAP)

Debug Adapter Protocol (DAP) は `deco-lsp` と同じ `Content-Length` フレーミングと stdio サブプロセス監視パターンを再利用できる一方、gutter ブレークポイント、停止行オーバーレイ、変数・ウォッチ・デバッグコンソール等の UI 要素が多いため、上記の項目群の後に着手します。

## ネイティブ構成を活かした複数 Workspace 切り替え

<a id="beyond-vs-code"></a>
<a id="several-workspaces-switched-between"></a>

VS Code で複数プロジェクトを並行編集する場合はウィンドウごとに Electron プロセスを起動する必要がありますが、`deco` は軽量な単一ネイティブプロセスであるため、同一プロセス内で複数の workspace（ルートパス、スコープ設定、タブ集合）を保持して瞬時に切り替える計画です。

1. **実装済み**: `workbench.action.files.openFolder` (`ctrl+k ctrl+o`) による動的 workspace ルート切り替え（`.deco/settings.json` / `.vscode/settings.json`・スニペットの再読込、Explorer・Quick Open・全文検索・拡張機能ホスト・LSP・Git の再アタッチ）。
2. **次段階**: タブ管理と同じ zipper 構造で複数 workspace を同時に保持し、`deco.workspaces.switch` と side bar 一覧から瞬時に切り替え可能にする（既定ではアクティブな workspace の LSP サーバのみを稼働させ、メモリと CPU 消費を抑える）。

## 完了済みの共通基盤

<a id="the-gaps-behind-the-features"></a>

上記の機能群の前提となっていた 3 つの基盤はすべて実装完了しています。

- **`WorkspaceEdit`（実装済み）**: バージョン検証・原子的適用・未オープンファイルのタブ展開・全対象ファイルをまたぐ単一 `ctrl+z` undo を備え、LSP rename (`F2`)、code action (`ctrl+.`)、workspace 横断置換 (`ctrl+shift+h`) で稼働しています。
- **正規表現検索・置換（実装済み）**: `alt+r` による線形時間正規表現検索とキャプチャグループ展開がファイル内検索・workspace 全文検索・リモート検索で稼働しています。
- **完全な LSP / VS Code スニペット対応（実装済み）**: タブストップ、ミラー編集、ネスト、選択肢、正規表現変換、全 VS Code 変数、ユーザースニペットファイル、および `editor.tabCompletion` による `Tab` 展開が稼働しています。
