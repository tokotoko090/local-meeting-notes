@echo off
setlocal
if exist "%~dp0rust-dev\LocalMeetingNotesDev.exe" (
  start "" "%~dp0rust-dev\LocalMeetingNotesDev.exe"
  exit /b
)
set "lmn_dev=%LOCALAPPDATA%\LocalMeetingNotesDevApp"
for /f "tokens=2,*" %%A in ('reg query "HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LocalMeetingNotesDev" /v InstallLocation 2^>nul') do if "%%A"=="REG_SZ" set "lmn_dev=%%B"
if exist "%lmn_dev%\LocalMeetingNotesDev.exe" (
  start "" "%lmn_dev%\LocalMeetingNotesDev.exe"
  exit /b
)
if exist "%~dp0production-dev\LocalMeetingNotesDev.exe" (
  start "" "%~dp0production-dev\LocalMeetingNotesDev.exe"
  exit /b
)
echo Run npm.cmd run install:dev to install Local Meeting Notes ^(Dev^).
exit /b 1
