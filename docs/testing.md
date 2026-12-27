# テスト構成

`deco` は各 crate 内の単体テストと、実ディレクトリ・キーイベント・画面描画を通して結合動作を検証するエンドツーエンド (E2E) シナリオの 2 層、およびコンテナ内仮想ディスプレイでの GPU フロントエンドテストで品質を検証しています。

- **単体テスト（約 1,750 件）**: 各 crate のモジュール内に配置され、rope 編集、JSONC スコープ解決、キーマップ解決、LSP フレーミング、セルレンダラなどを個別に検証します。
- **E2E シナリオ（[`crates/deco-e2e`](../crates/deco-e2e)、約 130 件）**: 一時ディレクトリ上に擬似的なホームディレクトリと workspace を構築し、実際のバイナリと同じ起動処理・キーイベント変換・イベントループ (`deco_tui::Driver`)・画面サニタイズを通して画面表示とディスク上のファイルを検証します。

```console
$ cargo test --workspace --all-features   # 全単体テストと E2E シナリオを実行
$ cargo test -p deco-e2e                  # E2E シナリオのみ実行
$ cargo xtask ci                          # fmt、clippy、rustdoc、docs --check、全テストを実行
$ cargo xtask host-test                   # Node 22 拡張機能ホストの単体・結合テストを実行
```

## E2E シナリオの設計

```rust
use deco_e2e::Scenario;

#[test]
fn a_workspace_settings_file_beats_the_users_own() {
    let scenario = Scenario::new("workspace-layer")
        .user_settings(r#"{ "editor.tabSize": 8, "editor.insertSpaces": true }"#)
        .workspace_settings(r#"{ "editor.tabSize": 2 }"#)
        .file("a.txt", "x\n");
    let mut editor = scenario.launch(&["a.txt"]);

    editor.press("tab");
    assert_eq!(editor.text(), "  x\n");
}
```

- **プロセス環境変数に依存しない隔離**: ホームディレクトリ、OS 別設定レイアウト (`Xdg` / `MacOs` / `Windows`)、対象 OS キーマップ、カレントディレクトリはすべて `Scenario` のデータフィールドとして渡されるため、並列テスト間で環境変数が競合せず、Linux 上で macOS や Windows の設定探索・キーバインドを再現できます。
- **決定的な時刻制御と実サブプロセス検証**: `Editor::wait` はスリープせずにエディタの論理時刻のみを進めて `files.autoSave` 等を瞬時に検証し、実際の LSP サーバサブプロセス (`examples/language_server.rs`) とパイプ通信するシナリオでは `Editor::settle_until` でアイドルポーリングを行います（LSP 非対象のシナリオではホスト環境にインストールされた `rust-analyzer` 等の影響を受けないよう既定で `"deco.lsp.enabled": false` が設定されます）。
- **失敗時の現場保全**: シナリオが panic した場合は一時ディレクトリを削除せずパスを出力し、失敗時点の全画面枠付きダンプを表示します。

## シナリオファイルの構成

| ファイル | 検証対象 |
| --- | --- |
| `tests/editing.rs` | インデント、打鍵速度に基づく undo グループ化、コメント、改行コード、Unicode、20 万行スケーリング |
| `tests/configuration.rs` | 設定スコープ優先順位、VS Code 設定フォールバック、破損 JSON 耐性、`--clean`、`--print-config` |
| `tests/keybindings.rs` | キー再割当、`-command` 解除、chord、`when` 句、OS 別キー |
| `tests/files.rs` | 別名保存、Untitled、タブ管理、一括保存、自動保存、外部変更検知と Revert |
| `tests/navigation.rs` | Quick Open、行移動、ファイル内検索・置換、正規表現、workspace 全文検索・一括置換、コマンドパレット |
| `tests/appearance.rs` | 拡張機能テーマ読み込み、極小〜大画面サイズでの描画境界、制御文字無害化、全角文字配置 |
| `tests/language_servers.rs` | 実パイプ越しの LSP サーバ（診断、hover、定義・参照、シンボル、補完、整形、非信頼 workspace サーバの拒否） |
| `tests/terminal.rs` | 統合ターミナルの起動・コマンド実行・複数シェル切替・終了検知 |
| `tests/usability.rs` | `--workspace`、`-g file:line:col`、設定・キーバインドのライブ再読込、スニペット Tab 補完、`chat.disableAIFeatures`、Zen Mode、中クリック・ホイール操作 |
| `tests/workflow.rs` | 数百キー入力を連続実行する長時間セッション検証 |
| `crates/deco/tests/remote_editor.rs` | 実 `deco --server` サブプロセスと通信するリモート編集・検索・ツリー操作・ターミナル検証 |

## コンテナ内仮想ディスプレイによる GPU フロントエンド検証 (`gui-check`)

`deco_tui::Driver` だけでは検出できない `wgpu` / `glyphon` / フォントシェーピング層の実描画を検証するため、`cargo xtask gui-check` は Docker コンテナ内の Xvfb 仮想ディスプレイと Mesa ソフトウェア Vulkan/OpenGL ドライバ (lavapipe / llvmpipe) 上で実際の `deco --frontend gui` を動かし、キー・マウス操作と各ステップの PNG スクリーンショット・検証ログを `target/gui-check/<scenario>/` に出力します。

```console
$ cargo xtask gui-check                 # xtask/gui-check/scenarios 配下の全シナリオを実行
$ cargo xtask gui-check smoke           # 単一シナリオを実行
$ WGPU_BACKEND=gl cargo xtask gui-check # Vulkan の代わりに OpenGL バックエンドを使用
```

検証用コンテナイメージは digest 固定ベースイメージと [snapshot.debian.org](https://snapshot.debian.org/) の固定スナップショット・固定パッケージバージョンから再現可能にビルドされ、実行時は `--network=none`・全 capability 削除・読み取り専用ルートファイルシステム・非特権ユーザーで隔離されます。
