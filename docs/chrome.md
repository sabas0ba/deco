# 画面領域 (Chrome)

![ctrl+b と ctrl+j で side bar と panel を開閉しながらテキスト入力を継続する動作](img/chrome.svg)

`deco` はウィンドウを **エディタ領域**、左右いずれかの端に沿う **side bar**、下端に沿う **panel** の 3 領域に分割します。さらに `ctrl+k z` で周辺領域を一時的に隠す **Zen Mode** と、GPU フロントエンド向けの **ズーム操作**を備えます。

| キー | コマンド |
| --- | --- |
| `ctrl+b` | `workbench.action.toggleSidebarVisibility` |
| `ctrl+j` | `workbench.action.togglePanel` |
| `ctrl+shift+u` | `workbench.action.output.toggleOutput` |
| `ctrl+k z` | `workbench.action.toggleZenMode` |
| `ctrl+=` / `ctrl+-` / `ctrl+0` | `workbench.action.zoomIn` / `workbench.action.zoomOut` / `workbench.action.zoomReset` |
| コマンドパレット | `workbench.output.action.clearOutput` |
| コマンドパレット | `workbench.action.focusSideBar` / `workbench.action.focusPanel` |
| コマンドパレット | `workbench.action.focusActiveEditorGroup` |
| コマンドパレット | `workbench.action.closeSidebar` / `workbench.action.closePanel` |

side bar には[ファイルツリー](files.md)または [Source Control ビュー](git.md)を表示し、panel には[統合ターミナル](terminal.md)、[Problems ビュー](language-servers.md#the-problems-view)、または **Output ビュー** (`ctrl+shift+u`) を表示します。

### Output ビュー

`ctrl+shift+u` (`workbench.action.output.toggleOutput`) は panel 内に Output ビューを開き、`[config]`、`[lsp]`、`[git]`、`[ext]`、`[workspace]`、`[task]` の各サブシステムの稼働・警告ログを時系列で表示します。`↑` / `↓` / `pageup` / `pagedown` / `home` / `end` またはマウスホイールで履歴をスクロールし、`workbench.output.action.clearOutput` でログを消去できます。

## レイアウト計算

フロントエンドがウィンドウ全体のセル寸法を渡し、`Session` がエディタ・side bar・panel の矩形を算出します。折り返しと描画が同一の計算結果を参照するため、テキスト幅とカーソル座標のずれは生じません。

VS Code と同様に、まず下端から panel の行数を確保し、side bar はエディタと panel の双方の横に全高で配置されます。標準サイズは side bar が 30 列、panel が 10 行です。ウィンドウが狭い場合は各領域を縮小し、最小エディタ領域を確保できない場合は一時的に描画を省略して `no room for the side bar in this window` と通知します（表示フラグ自体は保持されるため、ウィンドウを広げると自動的に再表示されます）。

## Zen Mode とズーム

`ctrl+k z` (`workbench.action.toggleZenMode`) は現在の side bar および panel の表示状態を記憶したうえで両領域を閉じ、エディタ領域に集中できる画面に切り替えます（`inZenMode` コンテキストキーが `true` になります）。もう一度 `ctrl+k z` を実行すると、Zen Mode に入る前の side bar・panel 表示状態を復元します。

`ctrl+=` (`zoomIn`)、`ctrl+-` (`zoomOut`)、`ctrl+0` (`zoomReset`) はセッションのズーム段階（`-8`〜`+12`）を変更します。GPU フロントエンド (`--frontend gui`) では 1 段階あたり `1.1` 倍の比率でフォントサイズと行高をスケーリングし、ウィンドウ内に収まるセル行列数を自動再計算します。TUI フロントエンドでは文字サイズを端末エミュレータ側が管理するため、ズーム段階の通知のみを行います。

## キーボードフォーカスとコンテキストキー

領域の表示状態とキーボードフォーカスは分離されています。たとえば `ctrl+b` は side bar を表示・非表示にしますが、フォーカスはエディタに残ります。`when` 句で使用できるコンテキストキーは VS Code と同一です。

| コンテキストキー | 意味 |
| --- | --- |
| `sideBarVisible`, `panelVisible` | 該当領域が画面上に表示されている |
| `sideBarFocus`, `panelFocus`, `outputFocus` | 該当領域または Output ビューがキーボードフォーカスを持っている |
| `inZenMode` | Zen Mode が有効である |
| `editorTextFocus`, `editorFocus`, `textInputFocus` | エディタ本文がキーボードフォーカスを持っている |

side bar や panel にフォーカスがある間、文字入力・カーソル移動・undo・クリップボード操作が背後のドキュメントを書き換えることはありません。フォーカスを持つ領域を非表示にした場合や `workbench.action.focusActiveEditorGroup` を実行した場合は、フォーカスがエディタ本文へ戻ります。

## 設定と両フロントエンドの共通描画

`workbench.sideBar.location` で side bar の配置を `"left"`（既定）または `"right"` に切り替えられます。

TUI と GUI は同一の `Frame` を描画します。TUI レンダラが各領域を色付きセルグリッドとして構築し、GUI フロントエンドが指定フォントのメトリクスに従って背景矩形・テキストラン・`editor.cursorStyle` に応じたキャレットをピクセル座標へ配置します。全角文字や絵文字など 2 列幅のクラスタは単独ランとして座標指定されるため、後続カラムの整列が崩れません。

## 現在の制約

- マウスドラッグによる各領域の境界線リサイズおよび領域移動は未実装です。
