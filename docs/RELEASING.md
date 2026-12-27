# 開発と正式リリース

## Dev のビルドと導入

v1.3.0 の Windows・Mac 両版は `rust-ui` の React 画面と `src-tauri` の Rust 処理を Tauri 2 で接続します。Dev は既定のビルド、Stable は Cargo の `stable` 機能を有効にしたビルドです。画面上部の `DEV` と `STABLE` で確認できます。

- Windows x64 では Node.js 22.12 以降、Rust stable（MSVC x64）、Visual Studio Build Tools の C++ デスクトップ開発環境、WebView2 を用意します。Dev を閉じて `npm.cmd ci --ignore-scripts`、`npm.cmd run install:dev` を実行します。既存の Dev デスクトップショートカットは初回のみ `.validation/pre-rust-dev.lnk` に退避します。ショートカットを変更せずにビルドする場合は `npm.cmd run build:rust-dev` を使います。アプリの移動時は同じ階層の `resources` も必要です。
- Apple Silicon Mac では macOS 15 以降、Node.js 22.12 以降、Rust stable、Xcode 26 以降、CMake を用意します。Dev を閉じて `npm ci --ignore-scripts`、`npm run install:dev` を実行します。ビルドのみの場合は `npm run build:mac -- --dev` を使います。

Windows Stable のインストーラーは NSIS を用意して `npm.cmd run build:windows` で作ります。出力は `release/LocalMeetingNotesSetup-x.y.z.exe` です。Mac Stable は `LMN_MAC_UPDATE_PUBLIC_KEY` に公開鍵を設定し、`npm run build:mac` で DMG と更新用 ZIP を作ります。正式公開には後述の GitHub Actions を使います。

| | Windows | macOS |
| --- | --- | --- |
| Stable アプリ | `%LOCALAPPDATA%\LocalMeetingNotes` または登録済みのパス | `/Applications/Local Meeting Notes.app` |
| Dev アプリ | 作業フォルダの `rust-dev\LocalMeetingNotesDev.exe` | `~/Applications/Local Meeting Notes (Dev).app` |
| Dev 設定 | `%LOCALAPPDATA%\LocalMeetingNotesDev` | `~/Library/Application Support/Local Meeting Notes (Dev)` |
| Stable 設定 | `%LOCALAPPDATA%\LocalMeetingNotes` | `~/Library/Application Support/Local Meeting Notes` |

Windows は各版の設定フォルダ内の `rust-models` にモデルを保存します。Mac は Dev と Stable で `~/Library/Application Support/Local Meeting Notes/rust-models` を共用します。テスト専用のプロファイルは独立しています。旧版のモデルキャッシュは残ります。

初回セットアップではモデルの SHA-256 を照合し、同梱の `src-tauri/resources/test.wav`（JFK の演説の抜粋、約6秒）で空でない文字起こしが得られることを確認します。認識精度の評価は別途行います。自動選択では Windows は CUDA、Mac は Metal を優先し、失敗時は CPU で再試行します。Dev の自動更新は無効です。

## 録音と文字起こしのテスト

Windows Dev の実機テストは `cd src-tauri` の後に `cargo test --locked --release -- --include-ignored --test-threads=1`、リポジトリ直下で `npm.cmd run test:rust-ui -- --record --download` を実行します。後者はビルド済みアプリと Node.js の WebSocket を使います。どちらも実機マイク・PC音声を短時間録音し、確認後にテスト録音を削除します。後者は隔離先に base モデルをダウンロードし、画面の記録を `.validation` に残します。

Rust テストの `three_hour_pcm_boundary_preserves_adjacent_samples` は一時フォルダに約3.11 GBのテスト用WAVを書き出します。事前に空き容量を確認してください。既存の8ch録音の互換性確認には `LMN_LEGACY_TEST_DIR` にマイクと8chのPC音声がある旧録音フォルダの絶対パスを指定できます。読み取りのみです。`LMN_TEST_BASE_MODEL` に取得済みの `ggml-base.bin` の絶対パスを設定すると、テスト音声を分割し、CPUでの自動文字起こしと再起動後の再処理を比較します。各変数が未設定の場合、対応するテストは検査を省略します。

画面テストでは `--test-profile` と `.lmn-test` の両方で識別する隔離先だけで、分割間隔を1秒に短縮します。通常は3時間固定です。`LMN_TEST_EXE` に配備前の実行ファイルを指定できます。隣の `resources` に whisper.cpp とテスト音声が必要です。短時間の実機録音と、テスト音声を6組に分けた文字起こし・欠損テストを分けて行います。Stable は `--stable` を追加し、音声機器を使わないテストでは `--record` を `--setup` に替えます。

旧版の同じ配布区分から更新するときは、録音や文字起こしが終わってから旧アプリを閉じます。既存の設定と録音は削除せず、初回セットアップで保存先を確認します。Stable と Dev で同じ録音を開く場合は、同時に再処理や編集をしないでください。

## Dev の変更を共有する

修正は作業している OS の Dev で確認し、まとまるたびにコミットして `codex/…` の作業ブランチへ push します。別の PC では作業ブランチを取り込んで Dev を作り直します。作業ブランチへの push で両 OS の CI が動きます。リポジトリは公開設定です。

## Windows・macOS の共通リリース

1. `package.json`、`package-lock.json`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json` のアプリのバージョンをそろえ、リリース対象の変更を `master` に統合します。両 OS の配布物は同じコミットから作ります。
2. GitHub Actions の `Windows・macOS 正式リリース` を `master` で実行します。`prepare` は検証済みの配布物を Actions にまとめます。正式公開の指示があったときは `publish` を選び、バージョンと、利用者向けの変更点を日本語で入力します。ダウンロードリンクと補足はスクリプトが付けます。どちらも同じ Windows と Apple Silicon CI を使い、失敗したら公開を保留します。
3. `publish` は一つの `vX.Y.Z` ドラフトにインストーラーと更新用ファイルをそろえ、Assets に用途別の表示名を付けます。再開したドラフトでも表示名を照合します。ドラフトから配布ファイルを再取得し、GitHub のサイズと SHA-256、ビルド元コミットを照合して Latest にします。
4. 公開後は GitHub Latest と公開 URL のファイルを照合します。実機で確認できた項目をリリースノートに記します。Mac の初回起動、録音権限、Metal による処理は CI の更新テストとは別に実機で確認します。修正を再公開する場合は新しいバージョンを作ります。

検証用ファイル、音声、設定、キャッシュはローカルに保管します。配布物と日本語のリリースノートだけを公開します。

手動ダウンロードのファイル名は Windows が `LocalMeetingNotes-Windows-Setup-x.y.z.exe`、Mac が `LocalMeetingNotes-Mac-AppleSilicon-x.y.z.dmg` です。Windows の旧版のアプリ内更新には同じ EXE を従来の `LocalMeetingNotesSetup-x.y.z.exe` でも添付します。Mac の更新用 ZIP、署名付き `macos-update.json`、5ファイル分の `SHA256SUMS.txt` も添付します。

## 開発環境のない Windows での検証

Windows 配布版は WebView2 と同梱の whisper.cpp を使います。Python、Node.js、FFmpeg の事前インストールは不要です。音声認識モデルは初回に取得します。

GitHub Actions の `windows-clean` は使い捨ての Windows ランナー上で `scripts/verify-rust-windows.ps1` を実行します。ハッシュ照合済みの公開 v1.2.2 を日本語と空白を含む場所に導入し、上書き後の登録先・バージョン・設定と録音の保持を確認します。新規導入後は PATH を System32 に限定し、`scripts/verify-windows-ui.ps1` が Windows UI Automation で初回セットアップ、モデル取得、分割音声の文字起こし、再起動、欠損時の中止と続行を検証します。

この検証はレジストリとショートカットを変更するため、普段使う PC では実行しません。マイク、再生音、CUDA と終了時の更新は実機で別途確認します。

## Mac のインストールとアプリ内更新

Mac の Stable はアドホック署名で配布します。初回や従来の開発ビルドからの移行時は、GitHub Release の DMG を開き、`Local Meeting Notes.app` を `/Applications` または `~/Applications` に入れます。起動や更新後の録音時に macOS の確認を求められることがあります。[Apple の初回起動の案内](https://support.apple.com/ja-jp/102445)

Mac のアプリ内更新は、ZIP と同じ Release の署名付き `macos-update.json` を使用します。録音・文字起こし・編集中は適用を保留します。終了後に検証済みのアプリ本体を置き換え、次回の起動で新版を使います。権限などで置き換えられない場合は既存アプリが残るので、GitHub Release の DMG から入れ直せます。

公開用 Ed25519 公開鍵はリポジトリ変数 `LMN_MAC_UPDATE_PUBLIC_KEY` に SPKI DER の Base64 で登録します。PKCS#8 PEM の秘密鍵は `master` のみが使える Actions 環境 `stable-release` のシークレット `LMN_MAC_UPDATE_PRIVATE_KEY` に登録し、復旧用の暗号化バックアップを保存します。通常の CI は毎回の一時鍵で更新を検証します。公開用の鍵を失った場合は、新しい鍵を内蔵した DMG から移行します。

Mac の CI は Stable のビルド後に `node scripts/verify-mac-update.cjs` を実行します。Dev もビルドし、アプリのコード署名と DMG を検証します。アプリのアドホック署名と、更新ファイルを検証するための Ed25519 署名は別に扱います。
