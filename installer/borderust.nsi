; Borderust installer (NSIS). Built by the "Build" workflow:
;   makensis -DVERSION=0.1.0 -DEXE=borderust.exe -DOUTFILE=Borderust_0.1.0_x64-setup.exe installer/borderust.nsi
; VERSION may have a fourth part (test builds). Per user (no administrator
; rights), follows the Windows display language (English or German). `/S`
; installs silently, `/UPDATE` starts Borderust afterwards. An update from
; inside the program passes both.

Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !error "pass -DVERSION=x.y.z"
!endif
!ifndef EXE
  !error "pass -DEXE=<path to borderust.exe>"
!endif
!ifndef OUTFILE
  !define OUTFILE "Borderust_${VERSION}_x64-setup.exe"
!endif

!define APP "Borderust"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${APP}"

Name "${APP}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\${APP}"
InstallDirRegKey HKCU "Software\${APP}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APP} ${VERSION}"
; Windows wants exactly four parts, a release has three.
!searchparse /noerrors "${VERSION}" "" V1 "." V2 "." V3 "." V4
!ifndef V4
  !define FOURPARTS "${VERSION}.0"
!else if "${V4}" == ""
  !define FOURPARTS "${VERSION}.0"
!else
  !define FOURPARTS "${VERSION}"
!endif
VIProductVersion "${FOURPARTS}"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "FileDescription" "${APP} setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT"

!define MUI_ICON "icon.ico"
!define MUI_UNICON "icon.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "nsis-header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "nsis-sidebar.bmp"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "nsis-sidebar.bmp"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\borderust.exe"
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; The first language is the fallback; NSIS picks the Windows language when
; it is one of these.
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "German"

; Borderust holds its file while it runs.
!macro StopBorderust
  nsExec::Exec 'taskkill /F /IM borderust.exe'
  Pop $0
  Sleep 700
!macroend

Section "Borderust" SecMain
  !insertmacro StopBorderust
  SetOutPath "$INSTDIR"
  File "/oname=borderust.exe" "${EXE}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\borderust.exe"

  WriteRegStr HKCU "Software\${APP}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${APP}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "Niklas970"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\borderust.exe"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
SectionEnd

Function .onInstSuccess
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/UPDATE" $R1
  ${IfNot} ${Errors}
    Exec '"$INSTDIR\borderust.exe"'
  ${EndIf}
FunctionEnd

Section "Uninstall"
  !insertmacro StopBorderust
  Delete "$SMPROGRAMS\${APP}.lnk"
  DeleteRegKey HKCU "${UNINSTKEY}"
  ; Written by the setting "Start when signing in".
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "${APP}"
  DeleteRegKey HKCU "Software\${APP}"
  Delete "$INSTDIR\borderust.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
SectionEnd
