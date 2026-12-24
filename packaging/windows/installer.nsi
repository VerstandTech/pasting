; Pasting Windows NSIS Installer
; Build with: makensis -DVERSION=0.1.0 -DBIN_PATH=..\..\target\release\pasting-desktop.exe -DOUT_FILE=..\..\dist\windows-x86_64\Pasting-0.1.0-windows-x86_64-setup.exe installer.nsi

!include "MUI2.nsh"

!ifndef VERSION
  !define VERSION "0.1.0"
!endif

Name "Pasting ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\Pasting"
InstallDirRegKey HKCU "Software\Verstand\Pasting" "InstallDir"
RequestExecutionLevel user
Unicode true

!define MUI_ICON "..\..\apps\desktop\assets\app-icon.ico"
!define MUI_UNICON "..\..\apps\desktop\assets\app-icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\pasting-desktop.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch Pasting now"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

Section "Pasting" SecMain
  SectionIn RO

  ; Gracefully close running instance before replacing binary (supports silent /S auto-updates)
  nsExec::ExecToLog 'taskkill /IM pasting-desktop.exe /F'

  SetOutPath "$INSTDIR"
  File "/oname=pasting-desktop.exe" "${BIN_PATH}"
  File "..\..\apps\desktop\assets\app-icon.ico"

  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Start Menu shortcut
  CreateDirectory "$SMPROGRAMS\Pasting"
  CreateShortcut "$SMPROGRAMS\Pasting\Pasting.lnk" "$INSTDIR\pasting-desktop.exe" "" "$INSTDIR\app-icon.ico"
  CreateShortcut "$SMPROGRAMS\Pasting\Uninstall Pasting.lnk" "$INSTDIR\Uninstall.exe"

  ; Auto-start with Windows
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Pasting" '"$INSTDIR\pasting-desktop.exe"'

  ; Add/Remove Programs metadata
  WriteRegStr HKCU "Software\Verstand\Pasting" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting" "DisplayName" "Pasting"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting" "Publisher" "Verstand"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting" "DisplayIcon" "$INSTDIR\app-icon.ico"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting" "UninstallString" '"$INSTDIR\Uninstall.exe"'

  ; Relaunch automatically when invoked in silent (/S) auto-update mode
  IfSilent 0 +2
    Exec '"$INSTDIR\pasting-desktop.exe"'
SectionEnd

Section "Uninstall"
  nsExec::ExecToLog 'taskkill /IM pasting-desktop.exe /F'
  Delete "$INSTDIR\pasting-desktop.exe"
  Delete "$INSTDIR\app-icon.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$SMPROGRAMS\Pasting\Pasting.lnk"
  Delete "$SMPROGRAMS\Pasting\Uninstall Pasting.lnk"
  RMDir "$SMPROGRAMS\Pasting"

  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "Pasting"
  DeleteRegKey HKCU "Software\Verstand\Pasting"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Pasting"
SectionEnd
