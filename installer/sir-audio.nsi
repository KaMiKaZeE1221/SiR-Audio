; SiR Audio installer (NSIS 3, Unicode). Per user, no admin rights.
; Built by installer/build.ps1, which passes:
;   /DVERSION=0.1.0 /DSRCDIR=<release dir> /DROOTDIR=<repo root> /DOUTFILE=<setup.exe>

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define APPNAME "SiR Audio"
!define EXENAME "sir-audio.exe"
!define PUBLISHER "SiR_KaMiKaZeE"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SiRAudio"
!define APPKEY "Software\SiR Audio"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APPNAME}"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\${APPNAME}"
InstallDirRegKey HKCU "${APPKEY}" "InstallDir"
RequestExecutionLevel user
BrandingText "${APPNAME} ${VERSION}"

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APPNAME} Setup"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "${PUBLISHER}"

!define MUI_ICON "${ROOTDIR}\assets\icon.ico"
!define MUI_UNICON "${ROOTDIR}\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXENAME}"
!define MUI_FINISHPAGE_RUN_TEXT "Open ${APPNAME}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Quits a running copy and puts apps back on their old outputs. The app is never
; killed: that would leave other apps playing to a muted output.
; Leaves the exit code in $0 (2 = some closed apps still wait) and their names in $1.
!macro RESTORE EXE
  ${Do}
    nsExec::ExecToStack '"${EXE}" --restore'
    Pop $0
    Pop $1
    ${If} $0 == 0
    ${OrIf} $0 == 2
      ${Break}
    ${EndIf}
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${APPNAME} couldn't be closed.$\n$\nRight-click its tray icon and choose Quit, then press Retry." /SD IDCANCEL IDRETRY +2
      Abort "${APPNAME} is still running. Nothing was changed."
  ${Loop}
  Sleep 300 ; Windows may hold the exe for a moment after it exits
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${APPNAME} requires 64-bit Windows 10 or later." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "!${APPNAME} (required)" SecCore
  SectionIn RO
  ; The new copy does this, so it also works for one started from another folder.
  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "${SRCDIR}\${EXENAME}"
  !insertmacro RESTORE "$PLUGINSDIR\${EXENAME}"

  SetOutPath "$INSTDIR"
  File "${SRCDIR}\${EXENAME}"
  File "${ROOTDIR}\assets\Licences.txt"
  Delete "$INSTDIR\Barlow-OFL.txt" ; 0.1.0 had only this one
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${APPKEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${EXENAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" "$0"
  CreateShortcut "$SMPROGRAMS\${APPNAME}.lnk" "$INSTDIR\${EXENAME}"
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${EXENAME}"
SectionEnd

; Same value as the switch in the app's own settings.
Section /o "Start with Windows" SecStartup
  WriteRegStr HKCU "${RUNKEY}" "${APPNAME}" '"$INSTDIR\${EXENAME}"'
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "The mixer and a Start menu shortcut. No drivers or services."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Add a desktop shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartup} "Open SiR Audio when you sign in. You can change this in its settings."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ${If} ${FileExists} "$INSTDIR\${EXENAME}"
    ${Do}
      !insertmacro RESTORE "$INSTDIR\${EXENAME}"
      ${If} $0 != 2
        ${Break}
      ${EndIf}
      MessageBox MB_ABORTRETRYIGNORE|MB_ICONINFORMATION "These apps are closed and still set to the output ${APPNAME} used behind the scenes:$\n$1$\n$\nWindows can only put them back while they are playing sound. Open them, play something, then press Retry.$\n$\nOr press Ignore, and choose their output later in Windows Settings > System > Sound > Volume mixer." /SD IDIGNORE IDRETRY again IDIGNORE done
      Abort "Uninstall cancelled. ${APPNAME} is still installed."
      done:
      ${Break}
      again:
    ${Loop}
  ${EndIf}

  Delete "$SMPROGRAMS\${APPNAME}.lnk"
  Delete "$DESKTOP\${APPNAME}.lnk"
  DeleteRegValue HKCU "${RUNKEY}" "${APPNAME}"
  Delete "$INSTDIR\${EXENAME}"
  Delete "$INSTDIR\Licences.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTKEY}"
  DeleteRegKey HKCU "${APPKEY}"
  ; Settings in %APPDATA%\SiR Audio are left in place.
SectionEnd
