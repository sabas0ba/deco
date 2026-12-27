# 拡張機能とサンドボックス

VS Code のコード拡張機能はユーザーの全権限を持つ任意の JavaScript として実行されます。`deco` はコード拡張機能を別プロセスの Node ホスト上で実行し、既定でコンテナ隔離と capability broker による権限検査を適用します。

## 拡張機能コマンドの実行

<a id="running-one"></a>

`ctrl+shift+p` のコマンドパレットには、インストール済みの拡張機能が提供するコマンドが右列に拡張機能名付きで一覧表示されます。

![コマンドパレットに拡張機能のコマンドが表示される動作](img/extension-commands.svg)

コマンドを選択した時点で初めてホストが起動し、対象拡張機能をアクティベートしてコマンドを実行します（現時点では `onLanguage:` や `onStartupFinished` による自動起動は行いません）。コンテナイメージの初回取得中もエディタ画面はブロックされず、準備完了後にコマンドが実行されます。なお、カラー theme 拡張は `main` を持たない宣言的 JSON であるためホストプロセスを起動せずに動作します。

## 4 層の独立した隔離モデル

<a id="four-independent-layers"></a>
<a id="the-container"></a>

1. **第 0 層 — コンテナ隔離 (既定)**: digest 固定の Node 22 イメージ (`name@sha256:...`) を用い、`--network=none`（OS レベルの外部通信遮断）、`--read-only`、16 MiB の `noexec` `tmpfs`、`--cap-drop=ALL`、`--security-opt=no-new-privileges`、`--pids-limit`、および `extensions.host.maxOldSpaceSizeMb` に連動したメモリ制限付きで実行します。**workspace ディレクトリはコンテナにマウントされません**（ファイルアクセスはすべて broker 経由で行われます）。Podman または Docker が見つからない場合、プロセスモードへ暗黙フォールバックせず起動を拒否します。ローカルの Node 22.13+ 子プロセスとして実行する場合は、ユーザー自身の `settings.json` で `"deco.extensions.sandbox": "process"` を明示します。
2. **第 1 層 — Node Permission Model (`--permission`)**: Node 22.13 以降の安定版 `--permission` フラグにより、JavaScript 層より下でファイルシステム書き込み・子プロセス起動・worker 実行を禁止します（コンテナ内でも有効）。
3. **第 2 層 — ホスト bootstrap**: `fetch` 等のネットワークグローバルを削除し、`fs`、`net`、`http`、`child_process` 等の組み込みモジュール読み込みを遮断します。ホスト実装自身は `node:` プレフィックス付き組み込みモジュールのみを使用し、外部 npm 依存は **0 パッケージ**です（`extension-host/test/dependencies.test.js` で強制）。
4. **第 3 層 — Capability broker**: ホストから届くすべての JSON-RPC 要求を単一の `dispatch` 関数で検査します。

## Capability 宣言と権限管理

拡張機能は `package.json` の `deco` セクション（VS Code 側では無視されるフィールド）で必要な capability を宣言します。

```jsonc
{
  "name": "my-extension",
  "main": "./out/extension.js",
  "deco": {
    "capabilities": [
      { "capability": "readFile", "scope": { "kind": "workspace" } },
      { "capability": "network", "host": "*.example.com" }
    ]
  }
}
```

- **未宣言の要求は即座に拒否**: マニフェストに宣言されていない capability は確認プロンプトも出さず拒否されます。既存の VS Code 拡張機能は `deco.capabilities` を持たないため、保護対象の I/O を行う場合は宣言の追加が必要です。
- **宣言は上限であり自動付与ではない**: 宣言済み capability の扱いは `extensions.permissions.default`（`prompt`［既定: 初回確認して記憶］、`deny`［無人環境向け即時拒否］、`allow`［宣言範囲を自動許可］）に従います。
- **正規化パスによる境界検査**: `..` やプレフィックス一致 (`/project-secrets` 等) による `workspace` 外への到達を遮断します。

### 許可判断の保存と取り消し

<a id="where-a-decision-lives"></a>

ユーザーの許可・拒否の回答は設定ディレクトリ内の `permissions.json`（Unix ではパーミッション `0600`）に **拡張機能 ID とバージョンごと**に保存されます。拡張機能がアップデートされてバージョンが変わると未レビューのコードが実行される可能性があるため、自動的に再確認を行います。保存済みの判断はコマンドパレットの **Extensions: Forget a Permission Decision** (`deco.extensions.forgetPermission`) からいつでも取り消せます。

## AI 機能の無効化とホスト制御設定

信頼済み設定（`Default` および `User` スコープ）で以下のポリシー制御を行えます。

- **`"chat.disableAIFeatures": true`**: マニフェストで `"deco": { "ai": true }` を宣言している拡張機能、または VS Code の AI contribution（`chatParticipants`、`languageModels`、`languageModelTools`、`inlineCompletions`、`chatViewsWelcome`）を持つ拡張機能のコマンドをパレットから非表示にし、直接のコマンド実行およびホスト起動も拒否します。現在の状態は `deco --print-config` の `ai features` 行で確認できます。
- **`"extensions.host.enabled": false`**: すべてのコード拡張機能のホスト起動を無効化します（テーマ拡張は引き続き利用可能）。
- **`"extensions.host.startupTimeoutMs"` / `"extensions.host.maxOldSpaceSizeMb"`**: ホスト起動待機時間と Node V8 ヒープ上限 (`--max-old-space-size`)・コンテナメモリ上限を制御します。

## 現在利用可能な API と制限

<a id="what-an-extension-can-reach-today"></a>
<a id="what-is-still-not-connected"></a>

| ホスト呼び出し | 動作 |
| --- | --- |
| `commands.registerCommand` | コマンドを登録し `$/executeCommand` からの実行を受け付ける |
| `window.showInformationMessage` / `Warning` / `Error` / status bar 表示 | status bar にメッセージを表示 |
| `log.append` | `deco` 側の拡張ログに記録 |
| `fs.readFile` / `fs.writeFile` / `fs.stat` / `fs.readDirectory` | セッションの workspace 上（リモート接続時はリモートサーバ経由）で読み書き |
| `fs.createDirectory` / `fs.delete` / `fs.rename` / `fs.copy` | 両端パスの権限検査を行ったうえで実行（ゴミ箱 `useTrash` は非対応のため明示拒否、symlink はリンク自体を操作） |
| `workspace.applyEdit` | 開いているタブに対しては編集バッファへ 1 つの undo ステップとして適用し、未オープンファイルに対してはディスク（またはリモート接続）へ適用 |

上記以外の API（エディタ選択状態の参照、Quick Pick、Tree View、Webview、Debug Adapter、および `process`・`network`・`env`・`clipboard`・`secrets`・`openExternal` の実処理）は未実装であり、空配列などの偽装値を返さず「未実装の API 名」を明示したエラーを返します。

## 実ホストおよびコンテナを用いた検証

通常の `cargo test` は Node 非導入環境や Wine 上でも動作するようインメモリチャネルで broker と接続層を検証します。実 Node プロセスおよび実コンテナイメージを用いた結合テストは `cargo xtask host-test` で実行され、ホストプロセスの環境変数に `$GITHUB_TOKEN` 等の親プロセス環境変数が一切漏洩していないことも実プロセス上で検証しています。
