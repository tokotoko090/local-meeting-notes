!ifndef APP_VERSION
  !define APP_VERSION "0.0.0"
!endif

!ifdef DEV_EDITION
  !define APP_NAME "Local Meeting Notes (Dev)"
  !define EXE_NAME "LocalMeetingNotesDev.exe"
  !define INSTALL_KEY "LocalMeetingNotesDev"
  !define INSTALL_FOLDER "LocalMeetingNotesDevApp"
  !define SETUP_NAME "LocalMeetingNotesDevSetup"
!else
  !define APP_NAME "Local Meeting Notes"
  !define EXE_NAME "LocalMeetingNotes.exe"
  !define INSTALL_KEY "LocalMeetingNotes"
  !define INSTALL_FOLDER "LocalMeetingNotes"
  !define SETUP_NAME "LocalMeetingNotesSetup"
!endif
!define COMPANY_NAME "tokotoko090"

Name "${APP_NAME}"
OutFile "..\release\${SETUP_NAME}-${APP_VERSION}.exe"
InstallDir "$LOCALAPPDATA\${INSTALL_FOLDER}"
InstallDirRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "InstallLocation"
RequestExecutionLevel user
Unicode true

!ifdef RUST_STABLE
  !include "x64.nsh"
  !define STAGE "..\src-tauri\target\stable"
  LicenseData "${STAGE}\resources\notices\runtime-terms.txt"
  Page license
!endif
Page directory
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

!macro RequireClosed
  System::Call 'kernel32::SetEnvironmentVariable(t "LMN_INSTALL_TARGET", t "$INSTDIR") i .r0'
  ClearErrors
  ExecWait '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -Command "$$root = $$env:LMN_INSTALL_TARGET; $$app = Join-Path $$root ${EXE_NAME}; $$backend = Join-Path $$root resources\backend\LocalMeetingNotesBackend.exe; if (Get-Process LocalMeetingNotes,LocalMeetingNotesDev,LocalMeetingNotesBackend -ErrorAction SilentlyContinue | Where-Object { $$_.Path -eq $$app -or $$_.Path -eq $$backend }) { exit 1 }; exit 0"' $1
  IfErrors 0 +2
    StrCpy $1 1
  System::Call 'kernel32::SetEnvironmentVariable(t "LMN_INSTALL_TARGET", t "") i .r0'
  ${If} $1 != 0
    SetErrorLevel 1
    MessageBox MB_ICONEXCLAMATION|MB_OK "Local Meeting Notes を終了してから、もう一度実行してください。" /SD IDOK
    Abort
  ${EndIf}
!macroend

!include "LogicLib.nsh"

Section "Install"
  !insertmacro RequireClosed
  !ifdef DEV_EDITION
    IfFileExists "$INSTDIR\LocalMeetingNotes.exe" install_failed
  !else
    IfFileExists "$INSTDIR\LocalMeetingNotesDev.exe" install_failed
  !endif
  !ifdef RUST_STABLE
    ${IfNot} ${RunningX64}
      SetErrorLevel 1
      Abort "Windows x64 is required."
    ${EndIf}
    InitPluginsDir
    File /oname=$PLUGINSDIR\ensure-webview.ps1 "ensure-webview.ps1"
    DetailPrint "Checking Microsoft Edge WebView2 Runtime..."
    ClearErrors
    ExecWait '"$WINDIR\Sysnative\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File "$PLUGINSDIR\ensure-webview.ps1"' $1
    IfErrors 0 +2
      StrCpy $1 1
    ${If} $1 != 0
      SetErrorLevel 1
      MessageBox MB_ICONEXCLAMATION|MB_OK "Microsoft Edge WebView2 Runtime をインストールしてから、もう一度実行してください。" /SD IDOK
      Abort
    ${EndIf}
  !endif
  SetOutPath "$INSTDIR"
  ClearErrors
  !ifdef RUST_STABLE
    File /r "${STAGE}\*"
  !else
    File /r "..\dist-app\desktop\*"
  !endif
  IfErrors install_failed
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  FileOpen $0 "$INSTDIR\resources\installed-edition" w
  IfErrors install_failed
  FileWrite $0 "${INSTALL_KEY}"
  FileClose $0

  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\resources\AppIcon.ico"
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall.lnk" "$INSTDIR\Uninstall.exe"
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${EXE_NAME}" "" "$INSTDIR\resources\AppIcon.ico"

  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "Publisher" "${COMPANY_NAME}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
  Goto install_done
  install_failed:
    SetErrorLevel 1
    Abort "Could not install the application. Close Local Meeting Notes and retry."
  install_done:
SectionEnd

Section "Uninstall"
  !insertmacro RequireClosed
  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"

  !ifdef RUST_STABLE
    !include "..\src-tauri\target\uninstall-stable.nsh"
  !else
    !include "..\dist-app\uninstall-desktop.nsh"
  !endif
  Delete "$INSTDIR\resources\installed-edition"
  RMDir "$INSTDIR\resources"
  !ifndef RUST_STABLE
    Delete "$INSTDIR\vendor\ffmpeg.exe"
    RMDir "$INSTDIR\vendor"
  !endif
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\${INSTALL_KEY}"
SectionEnd
