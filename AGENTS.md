# Repository handoff

## Stable v1.3.1 のアップデート設定（2026-12-28）

- 下記の隔離テストに `--check-update` を加えると、再起動後に実際の GitHub Releases を手動確認する。`.validation/rust-ui-o3pFsx/update-result.png` は自動更新オフ、v1.3.0、最新版の表示を確認した画面。更新フォルダには設定ファイルのみで、取得・適用は開始されなかった。

- `codex/stable-update-settings` は `origin/master` の `38cdfc1` から分岐。v1.3.0 からの更新は旧版の終了時適用を使う。新しい即時再起動は v1.3.1 導入後から利用可能。設定画面は `rust-ui/UpdateSettings.tsx`、保存前の値と終了確認は `App.tsx`。通常保存とモデル再準備の両方で `autoUpdate` を渡し、既存の `updates/preferences.json` の enabled を引き継ぐ。
- `src-tauri/src/update_control.rs` が確認、取得、終了時の適用予約を管理。自動更新オフで保存すると進行中の取得が完了しても適用は保留。手動の予約で設定をオンに戻さない。再起動後は再確認・取得時にキャッシュを検証して再利用する。即時更新だけ Windows は `-Restart`、Mac は `--apply-and-restart` を渡す。通常終了時と失敗時は再起動しない。
- `cargo test --release --locked --offline --manifest-path src-tauri/Cargo.toml --features stable` は44件、同じコマンドで feature 指定なしは35件成功。各4件は既存の実機・大容量テスト等で無効。画面は `npm.cmd run build:rust-ui` 後 `node_modules\.bin\electron.cmd scripts/test-update-ui.cjs --preview` で Dev と Stable の通常幅・最小幅をモック検証。Electron が制限環境で終了コード -2147483645 になる場合は通常のデスクトップ環境で実行する。
- Windows で既存 Stable が動作中の場合、`--test-profile` だけでは多重起動防止を回避できない。今回の隔離用コピーは `.validation/update-settings-check/src-tauri/build.rs` の identifier だけを com.localmeetingnotes.updatecheck に変更してビルドした。`LMN_TEST_EXE` を `.validation/update-settings-app/UpdateCheck.exe` の絶対パスにして `node scripts/test-rust-dev.cjs --stable --setup` を実行し、保存、再起動後のオフ表示、文字起こしと分割音声の再処理を確認。隔離ビルドは配布しない。
- Windows 更新ワーカーは `.validation/lmn-restart-99c0e0fa5c1d46f18dadb269f0d030be` の模擬インストーラーで成功時のみ再起動、通常終了、失敗時の復元と設定保持を確認。Mac 実機、署名した配布物の更新、新バージョンを使った公開経路の検証は未実施。

## Windows・Mac 共通 Rust 版 v1.3.0

- Windows Server 2025 の Actions で WebView2 がデバッグ用ポート指定を反映せず、セットアップ画面が出ていても CDP の接続がタイムアウトした。待ち時間を増やしても解消しない。CI では `verify-windows-ui.ps1` がインストールしたアプリのプロセスに限定して UI Automation を使う。画面遷移中は消えた要素の Name が null になり得る。ローカルの CDP テストと同じ `makeSplitFixture` で6分割の両トラックを生成する。
- Mac は更新用 ZIP の実物から起動した Stable でも base・Metal 設定の保持と終了後の検証用設定・録音19件の SHA-256 一致を確認した。

- Mac 実機の最終確認は `ef38cc9`。46件成功。Dev の再導入後も Metal 選択を保持し、録音中の ⌘Q は終了確認を経由する。初回の権限ダイアログ、別の Mac、実時間で3時間連続の録音は未確認。テスト用更新鍵と GitHub の正式な配信用鍵を区別する。

- 統合作業は `codex/rust-desktop` で行い、Mac 実機の変更は `codex/rust-mac` から取り込む。Mac では通常の Dev と Stable だけが Stable の `rust-models` を共用する。録音、設定、テスト用プロファイルは分離する。
- M2・macOS 27.3 で Dev を導入。既に録音許可のある環境で待機メーター、約15秒の実録音を4秒ごとに4組へ分割、両入力のフレーム一致、自動・手動文字起こし、Metal と CPU、実サイズ3時間境界を確認。隔離環境で Stable DMG と一時鍵で署名した更新 ZIP の適用と改変拒否を確認。Developer ID・公証済みの配布ではない。
- Windows で Stable feature を付けた全44テストが成功。旧版からの検証はローカルの `.validation/rust-stable-upgrade/verify.py` で公開 v1.2.2 の更新ワーカーから隔離先へ導入。設定・録音の保持、CUDA、約3秒の WASAPI 録音を1秒ずつ4組に分割、欠損時の続行と中止、再起動・編集を確認。検証用コードや個人データを Git に含めない。
- Windows 配布は `scripts/build-rust-stable.ps1` と `installer/LocalMeetingNotes.nsi` の RUST_STABLE を使う。アプリ用ファイル一覧からアンインストール対象を生成する。WebView2 がない場合は Microsoft の署名を検証して Evergreen を導入する。未導入実機でのインストールは未確認。ライセンスの生成は `scripts/prepare-notices.cjs` と Windows の `scripts/prepare-notices.ps1`。更新時は `notices/runtime-terms.txt` と同梱 DLL も照合する。

- 両OSの Dev と Stable は `rust-ui/`（React）と `src-tauri/`（Tauri 2）。Stable は Cargo の feature `stable` で識別子・保存先・更新処理を切り替える。Mac は Apple Silicon、macOS 15 以上。ビルドには Xcode 26 以降、CMake、Rust、Node.js 22 を用意する。Swift の録音・更新ヘルパーと Rust の連携は `audio/mac.rs` と `mac_update.rs` を参照。従来の Electron・Python のビルドを現行配布に使用しない。
- Stable では `updates/preferences.json` を引き継ぎ、起動時に GitHub を確認。Windows の更新ワーカーには引数を個別に渡し、旧デスクトップと録音プロセスの両方に同一の Rust プロセス ID を指定する。Mac は署名検証と適用に Swift を使う。更新中は `updates/applying` の PID を確認する。Dev と `--test-profile` では更新を取得しない。
- Windows の `node scripts/test-rust-dev.cjs --setup --stable --download` は隔離環境で実録音なしの確認を行う。実機には `--setup` の代わりに `--record` を使う。`scripts/verify-rust-windows.ps1` は HKCU とショートカットを書き換えるため GitHub ホストの Windows ランナー専用。共通の配信は `release.yml` から行い、旧クライアント用 EXE も維持する。Rust 版では FFmpeg の配布は不要。
- `npm.cmd run install:dev` は Windows のみ `scripts/build-rust-dev.ps1 -Shortcut` を呼び出す。`rust-dev/LocalMeetingNotesDev.exe` と隣の `resources` が必要。旧デスクトップリンクは `.validation/pre-rust-dev.lnk` に保存。旧版のアンインストールはしていない。ルートの cmd も Rust 版を優先する。Stable 用ビルドは `npm.cmd run build:windows`。開発手順は docs/RELEASING.md に記載。
- この端末では Rust が PATH に無い場合に `$env:Path="$HOME\.cargo\bin;$env:Path"` を使う。PowerShell 7 経由で起動した Windows PowerShell が Get-FileHash を解決できなかったのでビルド冒頭で PSHOME/Modules を優先する。制限環境では crates.io の名前解決、実機 WASAPI、音声合成、LOCALAPPDATA の参照に影響がある。実機テストは通常のデスクトップ環境で実行する。
- `scripts/prepare-whisper.ps1` は whisper.cpp b5907 の CPU・CUDA 12.4 版をハッシュ照合し、Visual Studio Build Tools の CRT・OpenMP と配置する。GPU 同梱でフォルダー全体は約 1.29 GB。セットアップ用の音声は whisper.cpp の JFK 演説の約6秒。推論が実行できることだけを確認する。`scripts/prepare-test-speech.ps1` で再生成可能。ユーザー音声をテスト音声に使わない。
- `src-tauri/src/main.rs` がセットアップと録音・処理の排他を管理。Dev データは既存の LocalMeetingNotesDev を使用し、`rust-setup-v1.json` と `rust-models` を追加する。旧設定の cuda 指定を引き継いだ場合、自動 CPU 切替には「自動（GPU優先）」を選択する。旧 Dev と同時に設定を編集しない。

### Windows Dev の3時間分割と再処理

- 配備した `rust-dev/LocalMeetingNotesDev.exe` の SHA-256 は `99ECCC98870DC2B44A34156CE221B5C22448E65C0FF90E366BF7C1E27D0FDD1F`。デスクトップの Dev リンクを確認済み。従来版は `.validation/pre-split-23266c94.exe` に退避。旧版では分割後の続きは扱えない。
- `audio.rs` の共通位置は48 kHzで518400000フレームごとに切り替える。マイクはモノラル、PC音声はステレオ、16 bit。`audio/convert.rs` はCPALがスピーカー位置を渡さないため標準的なWindowsの並びを仮定し、後方も含めて変換する。`parts.rs` は metadata.json の audio_parts と audio_end_frame を読み、`mic.wav`、`system.wav`、以降 `_002.wav` の順に復元する。録音フォルダごと保持すること。
- `engine.rs` は連続区間を一つの音声として読み、欠損後は元の位置から推論を再開する。推論は最大15分単位で、分割位置と重なる場合は区切りをずらす。`main.rs` の confirming でユーザーに中止・続行を確認し、続行時に再走査。`data.rs` が元の結果を backup_* に退避し、欠損を両MarkdownとJSONに残す。
- docs/RELEASING.md の環境変数 LMN_LEGACY_TEST_DIR（今回の旧8chフォルダ）と LMN_TEST_BASE_MODEL（`.validation/engine-smoke/profile/rust-models/ggml-base.bin`）を両方設定し、`cargo test --locked --offline --release -- --include-ignored --test-threads=1` が39件成功。Clippy の `-D warnings` も成功。3時間相当の合成PCM約3.11 GBを実際に書き出して境界前後を照合。CPUで自動文字起こしと再起動後の再処理が一致。実時間3時間の録音は未検証。
- `npm.cmd run build:rust-ui` と `cargo build --locked --offline --release` で作成。`.validation/split-stage` に配備前のEXEと同一の resources を配置し、LMN_TEST_EXE にEXEの絶対パスを指定して `node.exe scripts/test-rust-dev.cjs --record` を実行。`.validation/rust-ui-yASf7B` で実機1秒分割、CUDA、6組の通し処理、再起動、欠損時の中止と続行、警告・時刻・バックアップを確認。実録音は削除済み。画面遷移中の終了操作は処理中ダイアログになるのでテストは録音開始ボタンの復帰を待つ。

## Windows and encoding

- Use PowerShell 7, `npm.cmd` / `npx.cmd`, literal file paths and explicit UTF-8. Console mojibake is not evidence of corrupted files. Before edits inspect `git status --short`, exact targets with `rg -n`, then verify scoped diffs. Preserve unrelated changes and Japanese copy.
- Packaged GUI executables must be launched with `Start-Process -Wait -PassThru` when waiting for completion; direct PowerShell `&` can return early. Use `-WindowStyle Hidden` for background helpers.
- Never commit recordings, transcripts, user settings, models, `.validation/`, or build outputs. Use dedicated recording/data folders for real-device tests. Preserve existing files during installer verification.
- Update this file with reusable findings before completing work.

## Windows v0.3.0 correction

- Draft `3eac0985e40c40ffd7ad1fa392235794d43dc907` reproduced the reported `_MEI.../lib/ffmpeg/tools/ffmpeg/bin/ffmpeg.exe` failure: CI copied a Chocolatey shim instead of ffmpeg. `scripts/prepare_windows_ffmpeg.py` now verifies the published ZIP checksum, extracts the real executable and validates a relocated EXE with an actual WAV conversion before atomic replacement. NSIS installs sibling `vendor/ffmpeg.exe`; the spec excludes the vendor directory.
- Frozen `resolve_ffmpeg()` accepts a managed `components/ffmpeg/current.json` path contained within that component directory, then installed sibling vendor. It never selects PATH or `_MEIPASS` shims. Development may use PATH. Do not restore the old `Get-Command ffmpeg.exe` copy.
- Silent WASAPI reads need a stop waiter that calls `stream.stop_stream()`; otherwise recording stop can time out without finalizing WAV. The waiter finishes before resource close. Keep Mac recording separate.
- Windows clipboard stdin must explicitly decode UTF-8 and use `ReadToEnd`, with binary subprocess input to retain exact newlines. The old PowerShell `$input` pipeline corrupted Japanese. Real clipboard readback verified Japanese, emoji and trailing LF.
- Settings now expose and validate persisted model/device choices; capability defaults load before saved settings. Mac stays MLX-only with `large-v3-turbo` default. CPU fallback remains Windows-only.
- Read `docs/RELEASING.md` and `scripts/release*.py`. Never move existing v0.3.0 tag, publish that old draft, or mix new Windows builds with old Mac artifacts. Dual-platform releases must use one verified SHA; Windows-only v1 releases explicitly use `--platforms windows`.

## Windows v1 release

- v1.0.0 uses the corrected 040a873 source as its base. Preserve the dirty root and the existing correction branch; implement in a dedicated checkout. Existing v0.3.0 tags/drafts are historical and must not be replaced.
- Runtime versions in package.json/package-lock.json, backend/server.py and backend/meeting_notes.py must agree. Installer filename is LocalMeetingNotesSetup-<version>.exe.
- Updates require an exact version-matched filename, positive asset size and GitHub `digest` in `sha256:<64 lowercase hex>` form. Download into `.part`, verify size/hash before atomic replacement, and reverify before launch. Missing digest fails closed. The existing /api/update interfaces are retained.
- Updater launcher uses UTF-16LE EncodedCommand and PowerShell single-quoted paths, waits for the app PID to exit and passes NSIS `/D=<current install directory>`. Keep the directory argument last. Input monitors also block updates.
- `scripts/release.py --platforms windows` selects Windows-only assemble/check/draft/publish. Default remains both OSes with both validation files. Tags and master must match the artifact source; downloaded draft assets are rehashed before publication.
- `scripts/verify_windows_package.py` tests a packaged EXE with developer PATH removed and isolated Unicode data. Use it on the installed EXE as well as in CI. This host has no Windows Sandbox; isolated local checks do not establish separate-PC compatibility. User authorized publication with this limitation stated in release notes.
- PyInstaller onefile has a launcher PID and a different HTTP server child PID; do not assert equality in startup tests. Stop through /api/shutdown and wait for the launcher; killing only the launcher leaves the server alive and temp-directory cleanup locked. Prompt-save tests must seed an existing chatgpt_prompt.md, since the API edits existing output only.
- NSIS stops only processes whose Path matches the destination executable. Use SetEnvironmentVariable to pass the target path and escape PowerShell dollars as `$$` in NSIS. A blanket `taskkill /IM` stops unrelated installations and must not return.
- For Python subprocess installer tests, NSIS `/D=` must be the unquoted final command-line tail; list-to-command-line quoting of an argument with spaces is rejected by NSIS. Use a quoted executable followed by raw ` /S /D=<absolute test path>`; never interpolate arbitrary shell commands.
- Isolated DATA_ROOT also isolates server GPU components. Copy verified GPU DLLs into the isolated data's gpu-runtime (or install them through the setup API) before asserting CUDA. Missing isolated DLLs correctly produce a CPU fallback; a normal-path CLI CUDA check does not test that isolated server configuration.
- The gyan download may stall before ZIP bytes arrive. For a local offline rebuild only, stop that specific download process and validate cached vendor/ffmpeg.exe using scripts.prepare_windows_ffmpeg.validate_standalone before invoking PyInstaller/NSIS directly. CI still requires a checksum-verified fresh download; never bypass a checksum mismatch.
- Japanese documentation lint requires sudachipy and sudachidict-core. Install into an ignored isolated directory and set PYTHONPATH for lint, not into packaged requirements. Repeated Windows sentence leads in OS-specific reference sections are intentional terminology.
- Clipboard, folder picker and update launcher must invoke `%SystemRoot%/System32/WindowsPowerShell/v1.0/powershell.exe` explicitly. Testing with only System32 in PATH exposed bare powershell lookup failures; do not reintroduce a dependency on developer PATH.
- v1 local verification: Python 90 (88 pass/2 environment skips), UI 94/94 and prompt UI 13/13; installed PATH-isolated startup, FFmpeg conversion, old executable overwrite/data hashes, real mic/loopback stop, cached turbo CUDA/FP16 and CPU/INT8, actual Japanese/emoji clipboard and restart passed. See docs/WINDOWS-V1-VALIDATION.md. CI-generated installers still require installed validation before publication; separate-PC/Windows 10/Mac checks were not performed.
- CI v1 package verification also exposed RUNNER~1 vs runneradmin during settings restart: resolve the existing temporary root before constructing chosen output paths. The app already canonicalizes persisted paths; never weaken persistence checks to bypass this path spelling difference.

## Verification on this host

- Python: `python -m unittest discover -s tests -v`; symlink escape test skips only Windows privilege error 1314, and native Mac helper tests require a Mac. No Windows security settings need changing.
- UI: fixture server on 8877 plus sequential Electron `scripts/verify-ui.cjs` / `scripts/verify-prompt-ui.cjs`; reports and screenshots live in ignored `build/`. A restricted shell produced Electron GPU exit `-1073741515`; normal desktop execution resolved it. Restricted System.Speech also reported no voices; normal desktop execution generated the test WAV.
- The root workspace was dirty on `master` at task start. The correction checkout is `.worktrees/windows-fix`, branch `codex/macos-support`; do not copy the old root source over this branch. Its pending work remains separate.
- v0.2.9 listens on 8765 even when `LOCAL_MEETING_NOTES_PORT` is set. Isolate its data with `LOCALAPPDATA`; new versions support `LOCAL_MEETING_NOTES_DATA_ROOT` and an alternate port.
- Windows packaged validation passed CPU/int8 and RTX 3080 CUDA/float16, real mic/loopback capture, stop, prompt save/copy and restart. See `docs/WINDOWS-VALIDATION.md`. UI regression counts are 94 + 13. The prompt saving-state test uses an explicit request gate because an 800 ms delay races hidden Electron frame acknowledgments on Windows.
- Windows CI temp paths may use `RUNNER~1` while `Path.resolve()` returns `runneradmin`. Compare resolved paths in ffmpeg tests; string comparisons against unresolved temp paths caused a false CI failure.

## Windows v1.1.0 desktop candidate

- Branch `codex/windows-desktop` starts from public v1.0.0's merge `6bab25a`. Build with Node.js 22.12+, x64 Windows, PyInstaller and NSIS using `npm.cmd run build:windows`. For a local offline build with dependencies and a verified `vendor/ffmpeg.exe` already available, run `& .\scripts\build-windows.ps1 -UseInstalledPythonDependencies -UseVerifiedFfmpegCache`. The cache path repeats the standalone conversion check. NSIS needs its UTF-8 input flag and may fail with an invalid DLL relocation error in the restricted Windows shell. The normal execution context succeeded.
- The installer uses the same executable and shortcut paths. The Electron EXE runs the onedir Python backend under `resources/backend`. Keep the backend console-enabled for the stdio handshake and hide it when spawning it and its Windows workers. The backend uses a loopback ephemeral port, validates the server PID before loading the window, and keeps the established LocalAppData settings, recording, model and GPU paths. Verified update installers must wait for both processes and use the desktop install root.
- The renderer supplies the pending job state before its request is sent. The backend serializes the idle-only shutdown check with job starts. The installer refuses to replace its target while the desktop, legacy app or backend process is running.
- Local artifact: `release/LocalMeetingNotesSetup-1.1.0.exe`, 284336014 bytes, SHA-256 `2053beadde663daed92db65f667c478727b3abdd3e1d9c15e2a101190e9545f6`. The final ASAR's `electron/main.cjs` matched the source. Python 90 passed/1 Mac-only skip, compiled UI 94/94, prompt UI 13/13, and the packaged backend verifier passed with only System32 in PATH. The installer was built locally for handoff.
- Upgrade validation used the hash-verified public v1.0.0 installer in an isolated Japanese path. It rejected replacing the running v1.0.0 process, then preserved exact settings and WAV hashes and opened the desktop app from the Start Menu shortcut. The validation scripts, local logs and captured test audio are in ignored `.validation`; restore the real shortcuts and uninstall registry after an isolated installer test.
- Device enumeration via the managed Electron backend hung when the list-devices worker inherited the backend's stdin. Give this worker `subprocess.DEVNULL` and keep the 15-second timeout. Direct invocation of the worker had already succeeded, so verify this through the packaged Electron-managed backend. The corrected package returned 46 devices in 0.41 seconds.
- Installed Windows 11 tests exercised Alt+F4 and continued capture/transcription after minimizing, restored the same window and backend via a second shortcut launch, and confirmed that saving and exiting waits for transcription output. After the device-list fix, the final installer passed the v1.0.0 upgrade again. Starting from the normal Record button, clicking the title-bar X and minimizing, reopening the same window, and choosing Save and Exit produced both WAVs, `transcript.md` and `chatgpt_prompt.md`. The microphone produced text in the final run and the PC playback sample produced text in the earlier run. The isolated sample WAVs, transcripts and local installer verification files remain in ignored `.validation`. Windows 10 and another PC were not tested.

## Windows v1.1.1 close control

- The Windows Electron launcher sets `desktop=windows` on the renderer URL. That window hides the header power button and routes the title-bar X and Alt+F4 through the same native close handler. Browser and Mac still expose their header action. A busy close defaults to returning to work, can minimize without interruption, and can explicitly save and exit. The idle-only shutdown check must stay atomic with the recording and transcription starts.
- Local installer: `release/LocalMeetingNotesSetup-1.1.1.exe`, 284336152 bytes, SHA-256 `3836e44919fff90a960fdaae53075e519de595a3d471537409d6ee5d56cac79d`. Python 90 passed/1 Mac-only skip, compiled UI 94/94 and prompt UI 13/13. The packaged Windows UI exposed only the native exit, and all three active close choices were exercised with a real recording. Save and Exit produced both WAVs, `transcript.md` and `chatgpt_prompt.md` before the window closed.
- A v1.1.0 to v1.1.1 overwrite preserved settings and recording hashes. The installed backend passed startup, device enumeration, Unicode persistence, FFmpeg conversion, restart and shutdown with only System32 in PATH.
- For isolated installer tests, wait for NSIS to finish writing the installer before opening it. `Test-Path` alone races the installer output handle and can cause WinError 32. Persist registry backups before installation, restore only after the installer actually starts, and call `winreg.SetValueEx(key, name, 0, kind, value)`. The first patch validation had a cleanup error that removed the real app's Windows registration; the existing executable hash and shortcut targets matched the v0.3.0 checkout, whose five registration values were restored and rechecked after the successful isolated overwrite. The real executable and shortcuts were retained.

## Windows v1.1.2 app icon and shortcuts

- The Windows build uses the same `native/macos/AppIcon-preview.png` as the React header. Pillow generates seven ICO sizes, and `scripts/package-windows.cjs` embeds them in the Electron executable with `resedit`. The packaged window uses the source PNG and NSIS shortcuts explicitly use `resources/AppIcon.ico`. Verification matched every embedded icon frame to the ICO and the 256px artwork pixel-for-pixel with the source PNG.
- The v1.1.2 installer at `release/LocalMeetingNotesSetup-1.1.2.exe` is 284437349 bytes, SHA-256 `e80a30cafc58fe3e51934fd75c4a36ee494e4e768f8075a421b2be9ed3a35d2c`. The build passed Python 90/91 with one Mac-only skip, Vite/TypeScript, and the staged Windows launch/device check.
- The user's installed v0.3.0 backend was idle on port 8765 and accepted normal shutdown. Waited for the PyInstaller parent and child before upgrading `%LOCALAPPDATA%\LocalMeetingNotes` to v1.1.2. The installed executable and icon hashes matched the build, settings and recording metadata were preserved, and both Desktop and Start Menu shortcuts referenced the installed executable and green ICO. The Desktop shortcut opened the installed Windows app. Verification did not force-stop the old process.

## Project-local Windows operation

- Windows taskbar labels use the EXE's PE version resources. `scripts/package-windows.cjs` now replaces Electron's ProductName, FileDescription, InternalName and OriginalFilename using resedit, alongside the icon. Existing pins created before the fix can retain `Electron.lnk` and may need to be pinned again from the updated app.

- `production/LocalMeetingNotes.exe` is the stable production entry point. The project launcher and Desktop shortcut target it. `scripts/build-windows.ps1 -AppOnly` stages and replaces production after the app has exited. Without `-AppOnly`, the same build also produces the local NSIS installer under `release`. Recording and settings remain in the established LocalAppData storage.
- Removed browser launch, updater UI and backend routes, and GitHub release publishing tooling from this checkout. The local Vite development server and Electron still serve the packaged React UI. The backend serves its SPA fallback for unknown GET paths, so check the response type when confirming a removed API.
- Cleaned 49 obsolete generated directories and installer files across the workspace. Python 66 passed with one Mac-only skip. Vite and TypeScript built, and the packaged backend verifier passed. Automatic approval review declined uninstall of the previous LocalAppData installation because it shares a directory with user data. The desktop shortcut was independently repointed to production.

## Windows meters and turbo

### 2026-11-14 silent tracks and interrupted recordings

- `backend/meeting_notes.py` checks WAV PCM in bounded chunks before FFmpeg or model loading. A missing file, zero-byte file, zero-frame WAV, or digital silence produces empty segments. Digital silence is exact sample silence; quiet nonzero speech stays eligible. Truncated WAV data is reported as an error. Windows recorder worker failures are logged and auto-transcription proceeds if a track retained frames.
- `python -m unittest discover -s tests -q` ran 70 tests with one Mac-only skip. The production packaged backend passed `POST /api/transcribe-existing` on an isolated Japanese-path folder using cached BASE/CPU and 12 seconds of PC audio, once with a digital-silent mic and once with no mic file. Both runs wrote three PC segments, an empty mic result, transcript, and prompt. Use `process_closed` with code 0 to verify this API job. Loopback HTTP from the sandbox returned WinError 10013 and required the normal desktop context.
- Built with `scripts/build-windows.ps1 -AppOnly -UseInstalledPythonDependencies -UseVerifiedFfmpegCache`. The first production swap hit a file lock from the running app, which sandboxed process enumeration did not show. Checked the real backend's `/api/health` for idle state, closed the desktop window normally, and promoted the already-built `dist-app/desktop` to `production`. The prior build is in `dist-app/previous-production`; the next normal build cleans `dist-app`. See the root AGENTS for the trimmed recording location and source validation.

- `backend/windows_transcription.py` owns Windows defaults (`large-v3-turbo` / `auto`), cache-first acquisition and per-job model reuse. Keep faster-whisper >= 1.2.1. A session is shared by mic/system and released after the job; download failures are not CUDA failures and must not trigger repeated downloads or a success event. Existing settings take priority over new defaults. Mac remains MLX-only.
- `record_device` measures the same int16 PCM written to WAV at about 10 Hz. Input test workers use `record-one --monitor-only --source mic|system` and create no audio files. Device enumeration/open must stay in the killable worker, not the HTTP server's process lock: audio drivers can hang. Stop sends stdin, then kills/reaps on timeout. A failed worker stops its sibling and exposes `audio-levels.error`.
- `audio_level` events update only latest server values, bypassing event history/logs. UI polling is 120 ms, stale cutoff 1.5 s, peak hold 350 ms, decay 4 dB/tick. Windows capability gates both display and API calls. Device/view changes, record/transcribe start, app exit, unmount and pagehide stop input testing; recording measurements continue from recording workers.
- Do not let generic model status events move the progress stage backwards from mic/system. Keep download/load detail visible independently. Shutdown must cancel a pending record/transcribe request waiting for monitor stop.
- Real-device turbo validation uses ignored `.validation/` and `HF_HUB_OFFLINE=1` after acquisition. GPU/CPU performance and accuracy comparisons were explicitly removed from scope; do not claim Mac-equivalent performance. Model weights and personal audio must never enter Git or Actions artifacts.
## Dev・Stable の開発と正式公開

- 共通配信の作業ブランチは `codex/unified-stable-release`。変更が確認できる単位で作業ブランチへ push し、別 OS では取り込んで Dev を作り直す。リポジトリは公開設定。正式公開はユーザーの指示で実施する。
- 両 OS の版は `package.json` の `version` と `package-lock.json` で管理する。Python の凍結ビルドにも `build-metadata/package.json` を同梱する。Windows CI の `verify_windows_package.py` は Electron を介さずにバックエンドを起動するため、環境変数だけでなく同梱ファイルから版を読める構成が必要。
- Mac Stable はアドホック署名を継続する。`electron/mac-update.cjs` が `macos-update.json` の Ed25519 署名を検証し、`MeetingUpdate.swift` が展開前にその ZIP のサイズ・SHA-256 を再照合する。旧アプリと候補は同じボリュームで `RENAME_SWAP` により交換する。既存の更新画面と録音・編集中の終了ガードを共用する。Sparkle は比較候補とし、現行 Electron の更新とデータ保護を実際の CI で確認できる自前の更新処理を採った。
- `.github/workflows/build.yml` は Apple Silicon CI で一時鍵を生成し、`scripts/verify-mac-update.cjs` で DMG の導入、署名付き更新、未保存時の保留、再起動、データ保持、48 kHz WAV 変換を確認する。Mac の WAV は miniaudio で変換し、Homebrew FFmpeg と PyAV は配布物から外す。初回も CI で確認し、実機の初回起動、録音権限、MLX は未確認と記す。
- `.github/workflows/release.yml` は `master` の手動実行専用。`prepare` は Actions 成果物の組み立て、`publish` はドラフト再取得・照合と Latest への公開。鍵は `stable-release` 環境と公開変数の設定を確認する。詳細は `docs/RELEASING.md`。
- Windows と Apple Silicon Mac は共通コードを使う。開発端末では `npm run install:dev` で Dev を導入する。OS 別の前提、保存先、移行、公開手順は [docs/RELEASING.md](docs/RELEASING.md) を参照する。
- チャネルのアプリ名・識別子・保存先は `electron/edition.cjs` で管理する。Stable の Windows 保存先とアンインストール登録は v1.0.0 から引き継ぐ。Dev と Stable の Electron プロファイルは分離し、パッケージ起動のバックエンドは OS が割り当てたポートを使う。通常の Dev と Stable は同じモデルキャッシュを使う。
- 共通の `vX.Y.Z` を GitHub Releases の Latest に指定する。両 OS の CI が通った一つのコミットから配布物と更新情報を作る。公開済みのタグとファイルを保持する。
- v1.2.2 は公開ページの先頭に Windows と Mac の直接リンクを置き、既存の6 Assets に用途別の表示ラベルを設定済み。GitHub REST API の `label` だけを変更し、ファイル名、ダウンロード URL、SHA-256 は更新前後で一致。公開 HTML と Windows EXE、Mac DMG、Mac 更新 ZIP とマニフェストの取得応答（HTTP 206）を確認した。
- 次回以降は `scripts/stable-asset-names.sh` が公開名を定義する。組み立てで Windows に手動用 EXE と旧版の更新用 EXE を同じ内容で用意し、Mac は手動用 DMG に新しい名前を付ける。Mac の更新用 ZIP と署名付きマニフェストの名前は維持する。公開前に新旧 EXE のバイト一致と、全ファイルの SHA-256 を照合する。
- `scripts/publish-stable.sh` は本文の冒頭に OS 別の直接リンクを生成し、手動用と更新用の Assets に用途別のラベルを設定する。既存のドラフトはファイルを再アップロードせずラベルを照合する。手順と公開後の確認は [docs/RELEASING.md](docs/RELEASING.md) を参照。
- 更新テストは `node --test tests/updater.test.cjs tests/mac-update.test.cjs` の4件が成功。実物の署名鍵や配布ファイルを使わず、組み立てから新規ドラフト・ラベルを更新するドラフトの公開までを模擬実行した。Windows 上の模擬実行でネイティブ版 `jq.exe` を使う場合は `jq --binary` で CRLF 出力を抑える。Actions は Ubuntu の jq を使う。
- Stable の更新は `electron/updater.cjs` で正式リリースを選び、取得時と適用前にサイズ・SHA-256 を照合する。Electron の終了処理では録音・文字起こし・編集状態を確認し、バックエンドの idle-only 終了と組み合わせる。Windows の更新ワーカーはアプリファイルだけを退避し、失敗時に復元する。Mac は署名付き更新を使い、終了後に確認済みのアプリ本体だけを置き換える。
- Windows の音声変換は miniaudio を使い、faster-whisper に PCM を渡す。Windows の PyInstaller パッケージには PyAV と Gyan 版 FFmpeg を入れない。faster-whisper 1.2.1 の任意デコーダ import をビルド時のコピーに対して変更する。依存の更新時は安定版の配布物を clean な Python 環境で再構築し、同梱ライセンスと実機での文字起こしを確認する。
- Windows の検証には `python scripts/verify_windows_package.py --exe production/resources/backend/LocalMeetingNotesBackend.exe` を使う。配布候補はインストールから確認する。NSIS の `/D=<インストール先>` は実際のコマンドラインの末尾に置く。PowerShell から NSIS に渡す引数は一つの配列にまとめる。
- Windows PowerShell に直接 `DETACHED_PROCESS` を指定すると、終了コード 0 でもコマンドが実行されない場合がある。更新では通常起動した PowerShell の `Start-Process` を使い、ワーカーが PID を記録してから Electron を終了する。保守端末の PowerShell モジュールパスを引き継いでも動くよう、SHA-256 は .NET で計算する。`node --test tests/updater.test.cjs` でワーカーとロールバックを実行できる。
- GitHub の Pull Request、コミット説明、リリースノート、作業報告は原則日本語で書く。実録音・設定・モデル・個別の検証ログは Git や CI のアップロード対象に含めない。
- Windows 配布版は Python・Node.js・FFmpeg の事前導入を前提にしない。WAV 用 FFmpeg のバイナリとライセンスを同梱し、対応ソースとビルドスクリプトを Release に添える。音声認識用モデルはアプリ内で取得し、Dev・Stable が同じ互換キャッシュを参照する。更新でモデルを消さない。
- 公開前は実機に加え、開発用 PATH と既存キャッシュを使わない環境で検証する。Sandbox が使えない場合は `scripts/verify-windows-clean.py` と Windows CI を使う。空キャッシュでモデルを取得し、設定保持、同梱 FFmpeg、オフライン CPU とプロンプト生成を確認する。ホストの開発環境・録音・モデルは削除しない。

## Dev の UI 確認版 — 2026-11-30

- Windows Dev にローカル配備してユーザーの確認を得た画面を、Windows Stable v1.2.1 に反映した。UI は共通コードに実装し、配備版はビルド時のエディションで選ぶ。v1.2.1 公開時は macOS のバージョンを別に管理していた。
- 録音画面で `input[type="checkbox"]` にテキスト入力欄の全幅・40px 指定が当たっていた。チェックボックスを個別に指定し、操作対象の大きさはラベルで検証する。録音のみを選んだ場合は録音画面のモデル操作を隠し、保存済み音声タブからモデルを選べるようにする。
- 録音の主操作は 860×640 の表示領域でもスクロール前に表示する。入力テストは録音見出しの隣に置き、モデルの取得状態・容量・進捗は同じ枠で表示する。設定の検出済みデバイス一覧は折りたたむ。
- Windows の UI fixture は `/api/model-setup` の状態を切り替えられる。Dev の操作は `scripts/verify-ui.cjs` の `dev-model-setup-and-record-only` で検証する。実インストール時はタイトルバーから閉じた後、Electron と Python の子プロセスがともに終了してから NSIS を起動する。
- Dev 確認版は Electron UI 95/95 とプロンプト UI 13/13 が成功。インストール済み Dev でビルド済み画面の配信と設定ファイルの SHA-256 が一致することを確認した。
