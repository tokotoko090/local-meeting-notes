# 開発と正式リリース

## Dev のビルドと導入

Windows Dev は Tauri 2、React、Rust で動きます。Node.js 22.12 以降、Rust stable（MSVC x64）、Visual Studio Build Tools の C++ デスクトップ開発環境、WebView2 を用意します。Dev を閉じて `npm.cmd ci`、`npm.cmd run install:dev` を実行します。既存の Dev デスクトップショートカットは初回のみ `.validation/pre-rust-dev.lnk` に退避します。ショートカットを変更せずにビルドする場合は `npm.cmd run build:rust-dev` を使います。アプリの移動時は同じ階層の `resources` も必要です。

Windows Stable のビルドは従来どおり Python 3.12 と NSIS を使います。Apple Silicon Mac は Node.js 22、Python 3.13、Xcode 26 以降が必要です。Mac の初回セットアップは `bash scripts/setup-mac.sh` です。作業中の Dev を閉じ、`npm run install:dev` を実行します。

| | Windows | macOS |
| --- | --- | --- |
| Stable アプリ | `%LOCALAPPDATA%\LocalMeetingNotes` または登録済みのパス | `/Applications/Local Meeting Notes.app` |
| Dev アプリ | 作業フォルダの `rust-dev\LocalMeetingNotesDev.exe` | `~/Applications/Local Meeting Notes (Dev).app` |
| Dev 設定・録音・ログ | `%LOCALAPPDATA%\LocalMeetingNotesDev` | `~/Library/Application Support/Local Meeting Notes (Dev)` |
| Stable 設定・ログ | `%LOCALAPPDATA%\LocalMeetingNotes` | `~/Library/Application Support/Local Meeting Notes` |

Windows Dev は Tauri のコマンドで画面と録音処理をつなぎます。モデルは初回セットアップで選んだものを Dev データフォルダの `rust-models` に取得し、SHA-256 と日本語音声での動作を確認します。「自動」では CUDA を優先し、使えない場合は CPU で再試行します。旧 Dev と Stable の Hugging Face キャッシュはそのまま残します。旧 Dev と Rust Dev は同じ設定ファイルを使うため、切り替えるときは先に片方を閉じてください。Mac のモデルキャッシュは引き続き共用です。Dev ではバックグラウンドの更新確認は無効です。

Windows Dev の実機テストは `cd src-tauri` の後に `cargo test --locked --release -- --include-ignored --test-threads=1`、リポジトリ直下で `npm.cmd run test:rust-ui -- --record --download` を実行します。後者はビルド済みアプリと Node.js の WebSocket を使います。どちらも実機マイク・PC音声を短時間録音し、確認後にテスト録音を削除します。後者は隔離先に base モデルをダウンロードし、画面の記録を `.validation` に残します。

Rust テストの `three_hour_pcm_boundary_preserves_adjacent_samples` は一時フォルダに約3.11 GBのテスト用WAVを書き出します。事前に空き容量を確認してください。既存の8ch録音の互換性確認には `LMN_LEGACY_TEST_DIR` にマイクと8chのPC音声がある旧録音フォルダの絶対パスを指定できます。読み取りのみです。`LMN_TEST_BASE_MODEL` に取得済みの `ggml-base.bin` の絶対パスを設定すると、テスト音声を分割し、CPUでの自動文字起こしと再起動後の再処理を比較します。各変数が未設定の場合、対応するテストは検査を省略します。

画面テストでは `--test-profile` と `.lmn-test` の両方で識別する隔離先だけで、分割間隔を1秒に短縮します。通常は3時間固定です。`LMN_TEST_EXE` に配備前の実行ファイルを指定できます。隣の `resources` に whisper.cpp とテスト音声が必要です。実機の録音テストと、合成音声を6組に分けた文字起こし・欠損テストを分けて行います。

旧版の録音と設定を引き継ぐ場合は、録音・処理が完了してから旧アプリを閉じます。Dev の初回起動前に `python scripts/migrate-dev-data.py` を実行してください。標準および設定済みの保存先にある録音フォルダをコピーし、ファイルごとに SHA-256 で照合します。Windows で導入済みの CUDA ランタイムも Dev 側へコピーします。Dev の保存先はコピー側の `output` です。元の設定は `migration-original-settings.json` でも確認できます。Dev の設定フォルダが既にある場合は処理を停止します。

## Dev の変更を共有する

修正は作業している OS の Dev で確認し、まとまるたびにコミットして `codex/…` の作業ブランチへ push します。別の PC では作業ブランチを取り込んで Dev を作り直します。作業ブランチへの push で両 OS の CI が動きます。リポジトリは公開設定です。

## Windows・macOS の共通リリース

1. `package.json` と `package-lock.json` の共通バージョンを上げ、リリース対象の変更を `master` に統合します。両 OS の配布物は同じコミットから作ります。
2. GitHub Actions の `Windows・macOS 正式リリース` を `master` で実行します。`prepare` は検証済みの配布物を Actions にまとめます。正式公開の指示があったときは `publish` を選び、バージョンと、利用者向けの変更点を日本語で入力します。ダウンロードリンクと補足はスクリプトが付けます。どちらも同じ Windows と Apple Silicon CI を使い、失敗したら公開を保留します。
3. `publish` は一つの `vX.Y.Z` ドラフトにインストーラーと更新用ファイルをそろえ、Assets に用途別の表示名を付けます。再開したドラフトでも表示名を照合します。ドラフトから配布ファイルを再取得し、GitHub のサイズと SHA-256、ビルド元コミットを照合して Latest にします。
4. 公開後は GitHub Latest と公開 URL のファイルを照合します。実機で確認できた項目をリリースノートに記します。Mac の初回から、更新の検証には Apple Silicon CI を使えます。ダウンロード後の初回起動、実機の録音権限、Metal/MLX は CI の更新検証に含まれません。修正を再公開する場合は新しいバージョンを作ります。

検証用ファイル、音声、設定、キャッシュはローカルに保管します。配布物と日本語のリリースノートだけを公開します。

v1.2.2 の次のリリースから、手動ダウンロードのファイル名は Windows が `LocalMeetingNotes-Windows-Setup-x.y.z.exe`、Mac が `LocalMeetingNotes-Mac-AppleSilicon-x.y.z.dmg` です。Windows の旧版のアプリ内更新には同じ EXE を従来の `LocalMeetingNotesSetup-x.y.z.exe` でも添付します。Mac の更新用 ZIP と署名付き `macos-update.json` は従来のファイル名を使います。FFmpeg の対応ソース ZIP と `SHA256SUMS.txt` も添付します。

## 開発環境のない Windows での検証

利用者の PC に Python、Node.js、FFmpeg を入れる必要はありません。配布版には Python と Electron の実行環境、文字起こしエンジン、WAV 用に構成した FFmpeg が含まれます。音声認識用モデルは初回にアプリから取得します。Dev と Stable が使うキャッシュはアプリのインストール先と別にあります。

Windows 用 FFmpeg は `scripts/build-windows-ffmpeg.sh` で公式ソースをクロスビルドします。Windows のビルドは `vendor/ffmpeg-windows-x64` を使い、空の場合は GitHub CLI で対象の Actions 成果物を取得します。ビルドはバイナリとソースの SHA-256、設定、WAV 変換を検証します。Windows の Release に `ffmpeg-9.1-windows-source.zip` を添付します。ZIP には、対応する未改変ソース、ライセンス、ビルドスクリプト、照合用ハッシュを含めます。

Windows Sandbox が使える場合は、ネットワークと作業用フォルダを割り当ててインストールから確認します。使えない場合は GitHub Actions の Windows ジョブを使います。`scripts/verify-windows-clean.py --stable <候補> --dev <Dev> --legacy <v1.0.0>` は、既存の開発ツールを PATH から外し、空のモデルキャッシュと一時プロファイルで実行します。両版のインストール、旧版からの上書き、FFmpeg、モデル初回取得、キャッシュ共有、`HF_HUB_OFFLINE=1` での CPU 文字起こし、設定と録音の保持、プロンプト生成を確認します。自動更新ワーカーの回帰テストは `node --test tests/updater.test.cjs`、配布候補の終了時更新と音声入出力、CUDA は実機で確認します。ホストの開発ツール、既存モデル、録音を削除して環境を用意しないでください。

## Mac のインストールとアプリ内更新

Mac の Stable はアドホック署名で配布します。初回や従来の開発ビルドからの移行時は、GitHub Release の DMG を開き、`Local Meeting Notes.app` を `/Applications` または `~/Applications` に入れます。起動や更新後の録音時に macOS の確認を求められることがあります。[Apple の初回起動の案内](https://support.apple.com/ja-jp/102445)

Mac のアプリ内更新は、ZIP と同じ Release の署名付き `macos-update.json` を使用します。録音・文字起こし・編集中は適用を保留します。終了後に検証済みのアプリ本体を置き換え、次回の起動で新版を使います。権限などで置き換えられない場合は既存アプリが残るので、GitHub Release の DMG から入れ直せます。

公開用 Ed25519 公開鍵はリポジトリ変数 `LMN_MAC_UPDATE_PUBLIC_KEY` に SPKI DER の Base64 で登録します。PKCS#8 PEM の秘密鍵は `master` のみが使える Actions 環境 `stable-release` のシークレット `LMN_MAC_UPDATE_PRIVATE_KEY` に登録し、復旧用の暗号化バックアップを保存します。通常の CI は毎回の一時鍵で更新を検証します。公開用の鍵を失った場合は、新しい鍵を内蔵した DMG から移行します。

配布する Mac 版は miniaudio で録音 WAV を変換します。Homebrew FFmpeg と PyAV を除いた構成で、配布パッケージから 48 kHz WAV を 16 kHz モノラル PCM16 に変換することを CI で確かめます。同梱ライセンスは [第三者ライセンス](../THIRD_PARTY_NOTICES.md) を参照してください。
