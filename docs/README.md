# deco ドキュメント

VS Code の設定・keybindings・カラー theme と互換性を持つ Rust 製テキストエディタ `deco` の詳細リファレンスです。全体概要および未実装機能の一覧は[トップレベルの README](https://github.com/sabas0ba/deco#readme) を参照してください。

| ページ | 内容 |
| --- | --- |
| [テキスト編集](editing.md) | カーソル移動、行・ブロックコメント、自動インデント、マルチカーソル、折り返し、undo |
| [タブと分割](tabs.md) | 複数ドキュメント管理、preview タブ、保存、外部変更検知、画面分割 |
| [画面領域 (Chrome)](chrome.md) | side bar・panel・Zen Mode のレイアウト計算とキーボードフォーカス |
| [統合ターミナル](terminal.md) | panel 内シェル実行、プロファイル設定、キー振り分け、VT パーサと描画 |
| [ファイルツリー](files.md) | workspace の遅延走査、ファイル作成・改名・削除、ツリー専用 undo |
| [Git 連携](git.md) | status bar 表示、gutter 差分記号、side-by-side diff、stage・unstage・discard・commit・branch 切替 |
| [シンタックスハイライト](highlighting.md) | TextMate scope 互換 lexer、対応言語、言語モード切替 |
| [検索と置換](find-and-replace.md) | ファイル内検索・置換、正規表現、workspace 横断一括置換 |
| [コマンドとナビゲーション](commands.md) | コマンドパレット、Quick Open (`file:line:col` 対応)、シンボル移動、全文検索、行移動 |
| [Language Server (LSP)](language-servers.md) | 診断、hover、定義・参照ジャンプ、補完、semantic tokens、整形、rename、code action |
| [スニペット](snippets.md) | タブストップ、変数、正規表現変換、ユーザースニペット、Tab 補完 |
| [マウス操作](mouse.md) | テキスト・タブ・ツリー・panel・ターミナル・prompt でのクリック、ドラッグ、ホイール操作 |
| [設定とテーマ](configuration.md) | `settings.json`、`keybindings.json`、文字エンコーディング、カラー theme、設定ホットリロード |
| [拡張機能とサンドボックス](extensions.md) | 4 層隔離モデル、capability broker、権限管理、AI 機能無効化設定 |
| [リモート開発](remote.md) | SSH・コンテナ・WSL 接続、リモートサーバの境界制限、ポート転送 |
| [テスト構成](testing.md) | 単体テスト、E2E シナリオ、コンテナ内 GPU フロントエンド検証 |
| [ロードマップ](roadmap.md) | 未実装機能、前提条件、段階的な実装計画 |

## SVG アニメーションの生成と検証

各ページのアニメーションは `deco` 自身のレンダラから生成されます。

```console
$ cargo xtask docs            # docs/img/*.svg を再生成する
$ cargo xtask docs --check    # コードとコミット済み SVG の一致を検証する
```

`deco_tui::render` はエディタセッションと端末サイズからフレームを純粋関数として計算します。`xtask/src/docs.rs` のシナリオが `Session` にキー入力を送って出力を SVG 化し、CI が `--check` で差分を検出します。GIF ではなくテキスト形式のアニメーション SVG とすることで、追加のエンコーダ依存を持たずに PR 上で差分を検証できます。各フレーム下部のキャプションは、そのフレームを生成したキー入力を示します。

## ドキュメントサイトの構成

本ディレクトリの内容は GitHub Pages により [sabas0ba.github.io/deco](https://sabas0ba.github.io/deco/) として公開されます。テーマ定義は外部 gem に依存せず `_layouts/default.html`、`_data/nav.yml`、`assets/css/deco.css` に配置しており、`crates/deco-theme/src/defaults.rs` の `Default Dark Modern` および `Default Light Modern` と同じ配色を使用します。

```console
$ cd docs && bundle install
$ bundle exec jekyll serve    # http://127.0.0.1:4000/deco/ でローカルプレビューを起動する
```
