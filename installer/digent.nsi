; The Digent installer for 64-bit Windows, for the signed-in user (no administrator needed).
; Build: makensis -DVER=2.0.0 -DEXE=<digent-desktop.exe> -DCLI=<digent.exe> -DOUT=<setup.exe> installer/digent.nsi
Unicode true
!include "x64.nsh"
!include "MUI2.nsh"
!define APP "Digent"
!define OWN "Software\Digent"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Digent"
Name "Digent ${VER}"
OutFile "${OUT}"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Digent"
InstallDirRegKey HKCU "${OWN}" "Program"
SetCompressor /SOLID lzma
VIProductVersion "${VER}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} installer"
VIAddVersionKey "FileVersion" "${VER}"
VIAddVersionKey "LegalCopyright" "MIT licence"

!define MUI_ICON "digent.ico"
!define MUI_UNICON "digent.ico"
!define MUI_DIRECTORYPAGE_TEXT_TOP "The program goes into this folder. Your data is kept apart from it, in the Digent folder of your Windows profile."
!define MUI_FINISHPAGE_RUN "$INSTDIR\Digent.exe"
!define MUI_UNCONFIRMPAGE_TEXT_TOP "This removes the program. Your settings, digests and audit log stay on this computer."
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "Digent needs 64-bit Windows." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

; The program never goes into the data folder.
Function .onVerifyInstDir
  StrCmp $INSTDIR "$LOCALAPPDATA\Digent" 0 +2
    Abort
FunctionEnd

; Windows keeps a running program from being replaced or removed.
!macro NOT_RUNNING un
Function ${un}NotRunning
  again:
  IfFileExists "$INSTDIR\Digent.exe" 0 done
  ClearErrors
  FileOpen $0 "$INSTDIR\Digent.exe" a
  IfErrors 0 closed
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Digent is open. Close it, then choose Retry." /SD IDCANCEL IDRETRY again
    SetErrorLevel 3
    Abort
  closed:
  FileClose $0
  done:
FunctionEnd
!macroend
!insertmacro NOT_RUNNING ""
!insertmacro NOT_RUNNING "un."

Section "Digent"
  StrCmp $INSTDIR "$LOCALAPPDATA\Digent" 0 fine
    MessageBox MB_ICONSTOP "This folder holds your Digent data. Choose another one." /SD IDOK
    SetErrorLevel 2
    Abort
  fine:
  Call NotRunning
  SetOutPath "$INSTDIR"
  File "/oname=Digent.exe" "${EXE}"
  File "/oname=digent-server.exe" "${CLI}"
  File "/oname=LICENSE.txt" "..\LICENSE-MIT"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\Digent.exe"
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\Digent.exe"
  WriteRegStr HKCU "${OWN}" "Program" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VER}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\Digent.exe"
  WriteRegStr HKCU "${KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  Call un.NotRunning
  Delete "$INSTDIR\Digent.exe"
  Delete "$INSTDIR\digent-server.exe"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${APP}.lnk"
  Delete "$DESKTOP\${APP}.lnk"
  DeleteRegKey HKCU "${KEY}"
  DeleteRegKey HKCU "${OWN}"
SectionEnd
