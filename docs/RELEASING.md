# 開発と正式リリース

## Dev のビルドと導入

Windows は Node.js 22、Python 3.12、NSIS を使います。Apple Silicon Mac は Python 3.13、Xcode 26 以降、FFmpeg が必要です。Mac の初回セットアップは `bash scripts/setup-mac.sh` です。作業中の Dev を閉じ、`npm run install:dev` を実行します。Windows では `npm.cmd run install:dev` でも実行できます。

| | Windows | macOS |
| --- | --- | --- |
| Stable アプリ | `%LOCALAPPDATA%\LocalMeetingNotes` または登録済みのパス | `/Applications/Local Meeting Notes.app` |
| Dev アプリ | `%LOCALAPPDATA%\LocalMeetingNotesDevApp` | `~/Applications/Local Meeting Notes (Dev).app` |
| Dev 設定・録音・ログ | `%LOCALAPPDATA%\LocalMeetingNotesDev` | `~/Library/Application Support/Local Meeting Notes (Dev)` |
| Stable 設定・ログ | `%LOCALAPPDATA%\LocalMeetingNotes` | `~/Library/Application Support/Local Meeting Notes` |

両版はそれぞれ OS が割り当てるループバックポートを使います。同じ版を開き直すと既存ウィンドウに戻ります。モデルは Windows では Hugging Face の既存キャッシュ、Mac では従来の Stable モデル用キャッシュを共有します。Dev ではバックグラウンドの更新確認は無効です。

旧版の録音と設定を引き継ぐ場合は、録音・処理が完了してから旧アプリを閉じます。Dev の初回起動前に `python scripts/migrate-dev-data.py` を実行してください。標準および設定済みの保存先にある録音フォルダをコピーし、ファイルごとに SHA-256 で照合します。Windows で導入済みの CUDA ランタイムも Dev 側へコピーします。Dev の保存先はコピー側の `output` です。元の設定は `migration-original-settings.json` でも確認できます。Dev の設定フォルダが既にある場合は処理を停止します。

## OS ごとの公開

- Windows のタグは `vX.Y.Z`、インストーラーは `LocalMeetingNotesSetup-X.Y.Z.exe`。GitHub の Latest に指定し、v1.0.0 の更新経路を維持します。
- macOS のタグは `macos-vX.Y.Z`、配布物は `LocalMeetingNotes-macos-arm64-X.Y.Z.dmg` と同名の ZIP。GitHub の Latest は Windows に維持します。
- `package.json` では Windows の `version` と Mac の `macVersion` を個別に更新します。Windows のバージョンを変更したら `package-lock.json` も更新します。
- CI は OS ごとに独立したジョブでテストとビルドを行います。Windows の公開可否は Windows の検証で判断します。

1. 対象のコミットから Windows は `npm run build:windows`、Mac は `npm run build:mac` でビルドします。
2. 新規導入、Dev と Stable の共存、録音、文字起こし、設定・音声の保持、更新を実機で検証します。Windows は v1.0.0 からの上書きと終了時の自動更新も検証します。SHA-256、ビルド元コミット、同梱ライセンスの確認結果を記録します。
3. 公開リポジトリの `master` が検証したコミットと一致することを確認します。該当コミットを指定して GitHub Release のドラフトを作り、検証した配布物と `SHA256SUMS.txt` を添付します。
4. ドラフトを再ダウンロードし、GitHub が表示するサイズ・SHA-256 と手元のハッシュが一致してから公開します。公開後もダウンロードと当該 OS の更新経路を確認します。公開済みのタグや配布物を修正する場合は新しいバージョンを作ります。

検証用ファイル、音声、設定、キャッシュはローカルに保管します。配布物と日本語のリリースノートだけを公開します。

## 開発環境のない Windows での検証

利用者の PC に Python、Node.js、FFmpeg を入れる必要はありません。配布版には Python と Electron の実行環境、文字起こしエンジン、WAV 用に構成した FFmpeg が含まれます。音声認識用モデルは初回にアプリから取得します。Dev と Stable が使うキャッシュはアプリのインストール先と別にあります。

Windows 用 FFmpeg は `scripts/build-windows-ffmpeg.sh` で公式ソースをクロスビルドします。Windows のビルドは `vendor/ffmpeg-windows-x64` を使い、空の場合は GitHub CLI で対象の Actions 成果物を取得します。ビルドはバイナリとソースの SHA-256、設定、WAV 変換を検証します。Windows の Release に `ffmpeg-9.1-windows-source.zip` を添付します。ZIP には、対応する未改変ソース、ライセンス、ビルドスクリプト、照合用ハッシュを含めます。

Windows Sandbox が使える場合は、ネットワークと作業用フォルダを割り当ててインストールから確認します。使えない場合は GitHub Actions の Windows ジョブを使います。`scripts/verify-windows-clean.py --stable <候補> --dev <Dev> --legacy <v1.0.0>` は、既存の開発ツールを PATH から外し、空のモデルキャッシュと一時プロファイルで実行します。両版のインストール、旧版からの上書き、FFmpeg、モデル初回取得、キャッシュ共有、`HF_HUB_OFFLINE=1` での CPU 文字起こし、設定と録音の保持、プロンプト生成を確認します。自動更新ワーカーの回帰テストは `node --test tests/updater.test.cjs`、配布候補の終了時更新と音声入出力、CUDA は実機で確認します。ホストの開発ツール、既存モデル、録音を削除して環境を用意しないでください。

## Mac の署名と公証

配布用ビルドには Apple Developer Program、Developer ID Application 証明書、`notarytool` のキーチェーンプロファイルが必要です。`LMN_MAC_SIGN_IDENTITY` と `LMN_MAC_NOTARY_PROFILE` は署名端末の環境変数で指定します。CI はアドホック署名でビルドします。正式公開の前に、署名・公証済みのビルドで録音権限、文字起こし、両版の共存、署名済み ZIP による更新を実機確認します。

配布前に Mac ビルドに含まれる PyAV、FFmpeg、依存ライブラリの構成を調べ、ライセンスと対応ソースの配布条件を確認してください。
