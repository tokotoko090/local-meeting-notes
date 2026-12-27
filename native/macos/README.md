# Mac版の構成

Apple Silicon、macOS 15 以降に対応します。ScreenCaptureKit からマイクと Mac の再生音を同じ時刻基準で受け取り、Rust 側で 48 kHz・PCM16 の WAV に保存します。マイクはモノラル、再生音はステレオです。3時間ごとに両方のファイルを切り替えます。映像ファイルは作成しません。

## 開発・ビルド

Node.js 22.12 以降、Rust stable、CMake、Icon Composer 対応の Xcode 26 以降が必要です。Xcode の初回設定とライセンス確認を済ませ、リポジトリのルートで実行します。すでに Dev が開いている場合は先に閉じてください。

```sh
npm ci --ignore-scripts
npm run install:dev
```

Dev は `~/Applications/Local Meeting Notes (Dev).app` に入ります。ビルドだけなら `npm run build:mac -- --dev` を使います。Stable は更新用の公開鍵を設定し、`npm run build:mac` で `release/Local Meeting Notes-darwin-arm64/Local Meeting Notes.app`、DMG、更新用 ZIP を作成します。署名と公開手順は[開発と正式リリース](../../docs/RELEASING.md)を参照してください。

アプリアイコンはAppleのIcon Composer形式から自動生成します。原本・ビルド手順は[アイコンの説明](ICON.md)を参照してください。

`scripts/build-mac.sh` が Tauri アプリと Swift 製の録音・更新ヘルパーを組み立てます。`scripts/prepare-whisper-mac.sh` は whisper.cpp のソースを SHA-256 で照合し、Metal と Accelerate を有効にして `whisper-cli` をビルドします。

## 文字起こし

初回セットアップで `base`、`small`、`medium`、`large-v3`、`large-v3-turbo`（初期値）から選びます。モデルの取得と動作確認が終わると録音できます。取得済みのモデルはオフラインで使えます。処理デバイスの「自動」は Metal を優先し、失敗時は CPU で再試行します。

分割録音は `metadata.json` と WAV を同じフォルダに残してください。「保存済み音声」でフォルダごと開くと、全区間をまとめて処理できます。

## 起動と権限

Finder からアプリを起動します。待機中の音量メーターでは許可ダイアログを表示しません。権限が未設定なら「録音を開始」を押し、マイクと「画面収録とシステムオーディオ」へのアクセスを許可してください。共有選択画面が出たらディスプレイを選びます。権限変更後に macOS が再起動を求めた場合はアプリを開き直してください。

「Macの再生音（全体）」には他のアプリの音も入ります。会議中は機密情報を含む別の音声を再生しないでください。待機中の入力は最小化で止まります。録音中の最小化では録音が続くため、終了する前に録音を停止してください。

## 保存先

| 版 | 既定の録音先 | 設定の保存先 |
| --- | --- | --- |
| Stable | `~/Documents/Local Meeting Notes` | `~/Library/Application Support/Local Meeting Notes` |
| Dev | `~/Library/Application Support/Local Meeting Notes (Dev)/output` | `~/Library/Application Support/Local Meeting Notes (Dev)` |

録音先は「設定」で変更できます。モデルは両版で `~/Library/Application Support/Local Meeting Notes/rust-models` を共用します。テスト専用のプロファイルではモデルも分離します。

## ネイティブヘルパーのインターフェース

- `MeetingAudio list-devices` がマイクの名前と ID を返します。`src-tauri/src/audio/mac.rs` が画面上の選択をマイク ID に対応付けます。
- `MeetingAudio stream [microphone-id]` がタイムスタンプ付きの音声を JSON Lines で Rust に渡します。待機中はファイルに書き込みません。録音時だけ `--interactive` を付け、必要に応じて権限を要求します。標準入力の EOF で停止します。
- `MeetingUpdate` が署名付きマニフェストを検証し、アプリ終了後に更新します。

## 確認

```sh
npm run build:rust-ui
cargo test --manifest-path src-tauri/Cargo.toml --locked --release
```

Stable のビルド後は `node scripts/verify-mac-update.cjs` で DMG と署名付き更新、改ざんした ZIP の拒否を検証します。Finder からの初回起動、権限の許可・拒否、マイクと再生音の分離、録音中の最小化、再起動後の再処理、Metal と CPU での文字起こしは実機で別途確認してください。
