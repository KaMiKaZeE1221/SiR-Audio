; SiR Audio installer (NSIS 3, Unicode). Per user. Only the sound device driver
; needs admin rights; its own installer asks for them.
; Built by installer/build.ps1, which passes:
;   /DVERSION=0.1.0 /DSRCDIR=<release dir> /DROOTDIR=<repo root> /DDRIVER=<USBip installer> /DOUTFILE=<setup.exe>

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "Sections.nsh"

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
!define MUI_WELCOMEPAGE_TEXT "This installs ${APPNAME} ${VERSION}. If it is already open, it closes first.$\r$\n$\r$\nIt also adds a free driver (USBip) that lets Windows see ${APPNAME}'s own sound devices. Windows asks for your permission once for that.$\r$\n$\r$\nWhile the driver installs, everything on USB drops out for a few seconds: mouse, keyboard, headset, drives. Finish any recording, call or file copy first.$\r$\n$\r$\nYou can leave the driver out on the next page. Everything else works without it."
!define MUI_FINISHPAGE_TEXT "$Finish"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXENAME}"
!define MUI_FINISHPAGE_RUN_TEXT "Open ${APPNAME}"

Var Finish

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

Section "Sound devices" SecDriver
  ; The app checks the file, runs it if a good driver isn't there yet, and says how it went.
  SetOutPath "$PLUGINSDIR\driver"
  File /oname=USBip.exe "${DRIVER}"
  DetailPrint "Installing the sound device driver. This can take a minute..."
  SetDetailsPrint none
  ExecWait '"$INSTDIR\${EXENAME}" --install-driver "$PLUGINSDIR\driver\USBip.exe"' $0
  SetDetailsPrint lastused
  SetOutPath "$INSTDIR"
  Delete "$PLUGINSDIR\driver\USBip.exe"
  ${If} $0 == 0
    DetailPrint "The sound device driver is ready."
    StrCpy $Finish "${APPNAME} is installed, with its sound devices. They appear in Windows while the mixer is on."
  ${ElseIf} $0 == 3010
    DetailPrint "The sound device driver is installed."
    StrCpy $Finish "${APPNAME} is installed, with its sound devices. They appear in Windows while the mixer is on.$\r$\n$\r$\nThe driver asks for a restart of Windows. Do that when it suits you. Nothing restarts by itself."
  ${ElseIf} $0 == 1223
    DetailPrint "The sound device driver was left out."
    StrCpy $Finish "${APPNAME} is installed, without its own sound devices, because Windows didn't get your permission. Everything else works.$\r$\n$\r$\nRun this installer again to add them."
  ${Else}
    DetailPrint "The sound device driver couldn't be installed ($0)."
    StrCpy $Finish "${APPNAME} is installed, but its sound device driver isn't (error $0). Everything else works.$\r$\n$\r$\nRestart Windows and run this installer again to retry."
  ${EndIf}
SectionEnd

Section /o "Desktop shortcut" SecDesktop
  CreateShortcut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${EXENAME}"
SectionEnd

; Same value as the switch in the app's own settings.
Section /o "Start with Windows" SecStartup
  WriteRegStr HKCU "${RUNKEY}" "${APPNAME}" '"$INSTDIR\${EXENAME}"'
SectionEnd

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${APPNAME} requires 64-bit Windows 10 or later." /SD IDOK
    Abort
  ${EndIf}
  ; For installing with /S when nobody is there to answer Windows.
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/NODRIVER" $1
  ${IfNot} ${Errors}
    !insertmacro UnselectSection ${SecDriver}
  ${EndIf}
  StrCpy $Finish "${APPNAME} is installed."
FunctionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "The mixer and a Start menu shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDriver} "SiR Game, SiR Mic and the others, as devices in Windows. Installs the USBip driver if it isn't there. USB devices drop out for a few seconds."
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

  ; Windows asks for permission, and only if the dashboard ever got a rule.
  ${IfNot} ${Silent}
    ExecWait '"$INSTDIR\${EXENAME}" --remove-firewall-rule'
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
  ${If} ${FileExists} "$PROGRAMFILES64\USBip\usbip.exe"
    MessageBox MB_OK|MB_ICONINFORMATION "${APPNAME}'s sound devices are gone. The driver behind them (USBip) is still installed, in case another program uses it.$\n$\nTo remove it too, go to Windows Settings > Apps > Installed apps." /SD IDOK
  ${EndIf}
  ; Settings in %APPDATA%\SiR Audio are left in place.
SectionEnd
