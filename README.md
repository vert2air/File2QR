# File2QR

[![CI](https://github.com/vert2air/File2QR/actions/workflows/ci.yml/badge.svg)](https://github.com/vert2air/File2QR/actions/workflows/ci.yml)
[![Release](https://github.com/vert2air/File2QR/actions/workflows/release.yml/badge.svg)](https://github.com/vert2air/File2QR/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
[![Rust Version](https://img.shields.io/badge/rust-1.85%2B-blue.svg)](https://www.rust-lang.org)
[![Crates.io](https://img.shields.io/crates/v/file2qr.svg)](https://crates.io/crates/file2qr)

任意のファイルをQRコードに分割して表示・復元するツール

## 特徴

### QRコード生成
  - L: 2953 byte/QR
  - M: 2331 byte/QR
  - Q: 1663 byte/QR
  - H: 1272 byte/QR
- xz圧縮オプション対応
- エラー訂正レベル選択

### データ復元
- 不足フラグメント表示
- 出力先ディレクトリ選択
- 復元後に出力フォルダを開く機能

### UI改善
- 行数・列数ボタン
- 全画面表示
- デフォルトscale: 2倍

## 構成

| ディレクトリ | 内容 |
|---|---|
| `core/` | QR の符号化・復元とファイル入出力 (GUI に依存しない) |
| `iced/` | iced 版 |
| `src-tauri/`, `ui/` | Tauri 版 |

## ビルド

```bash
cargo build --release
```

## 実行

```bash
cargo run --release
```

## Tauri 版 (開発中)

```bash
cargo run -p file2qr-tauri --release
```

- 画面は `ui/` (HTML/CSS/JavaScript、Node.js 不要)、Rust 側は `src-tauri/`
- Windows では MSVC ツールチェーンと WebView2 が必要
- Linux では `libwebkit2gtk-4.1-dev` などが必要
- `cargo run` は従来どおり iced 版を起動
- 配布用ビルド: `cargo build -p file2qr-tauri --release --features custom-protocol`

## 環境変数

```bash
# QRコード拡大率（デフォルト: 2）
FILE2QR_SCALE=5 cargo run

# レンダラー選択（デフォルト: 自動選択）
# 指定しない場合、wgpu → glow の順で自動試行
FILE2QR_RENDERER=wgpu cargo run  # wgpuのみ試行
FILE2QR_RENDERER=glow cargo run  # glowのみ試行
```

**レンダラーの自動選択:**
デフォルトでは、アプリが起動時に最適なレンダラーを自動的に選択します：
1. **wgpu**を試行（DirectX 12/Vulkan/Metal）
2. 失敗したら**glow**を試行（OpenGL 2.0+）

**トラブルシューティング:**
- 起動しない場合：ログを確認してどのレンダラーが試行されたか確認
- 環境変数で特定のレンダラーを指定すると、そのレンダラーのみ試行

## ライセンス

MIT License

## 仕様

詳細は `docs/spec.md` を参照してください。

---

## 開発者向け情報

### CI/CD

このプロジェクトはGitHub Actionsを使用しています：

- **CI**: プッシュ/PR時に自動テスト・ビルド（Linux/Windows/macOS）
- **Release**: タグプッシュ時に自動リリース作成

### リリース方法

```bash
# バージョンタグを作成してプッシュ
git tag v0.1.0
git push origin v0.1.0

# GitHub Actionsが自動的に:
# 1. Linux/Windows/macOS用バイナリをビルド
# 2. GitHubリリースを作成
# 3. バイナリをアップロード
```

### コードフォーマット

```bash
# フォーマット確認
cargo fmt -- --check

# 自動フォーマット
cargo fmt

# Linter実行
cargo clippy -- -D warnings
```

### テスト

```bash
# すべてのテストを実行
cargo test

# 詳細出力
cargo test -- --nocapture

# 特定のテストのみ実行
cargo test roundtrip

# カバレッジ（cargo-tarpaulinが必要）
cargo tarpaulin --out Html
```

**テスト内容:**
- ✅ **encode → decode ラウンドトリップテスト**
- ✅ 全エラー訂正レベル (L/M/Q/H)
- ✅ 圧縮あり/なし
- ✅ 大容量ファイル（複数QRコード分割）
- ✅ 特殊文字を含むファイル名
- ✅ バイナリデータ
- ✅ フラグメント欠損の検出
- ✅ フラグメント順序非依存性
- ✅ **UI状態管理テスト**（EncodePanel, DecodePanel, QrWindow）

**注意:** GUIの描画部分は自動テストできません。以下を手動確認してください：
- QRコード表示の正確性
- ボタンクリック時の挙動
- ウィンドウのリサイズ
- 全画面表示の動作

### 依存関係の更新

Dependabotが週次で自動的にPRを作成します。

手動更新:
```bash
cargo update
```
