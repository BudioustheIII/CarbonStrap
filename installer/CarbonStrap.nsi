; Setup for CarbonStrap. Scripts/build-release.ps1 builds it.
;
; The app knows how to install itself, so this only asks the questions and then runs its
; quiet installation. The app also adds the entry for uninstalling to the Windows settings.
;
; Silent use: CarbonStrap-Setup-<version>.exe /S [/D=C:\Folder\CarbonStrap]

Unicode true
SetCompressor /SOLID lzma
ManifestDPIAware true
RequestExecutionLevel user

!ifndef VERSION
  !error "VERSION is not set, use Scripts/build-release.ps1"
!endif
!define NAME "CarbonStrap"
!define EXE "..\target\release\${NAME}.exe"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

!include MUI2.nsh
!include LogicLib.nsh
!include Sections.nsh
!include WinVer.nsh
!include x64.nsh

Name "${NAME}"
OutFile "..\target\release\${NAME}-Setup-${VERSION}.exe"
InstallDir "$LOCALAPPDATA\${NAME}"
BrandingText "${NAME} ${VERSION}"
ShowInstDetails nevershow

VIProductVersion "${VERSION}.0"
VIAddVersionKey ProductName "${NAME}"
VIAddVersionKey ProductVersion "${VERSION}"
VIAddVersionKey FileDescription "${NAME} Setup"
VIAddVersionKey FileVersion "${VERSION}"
VIAddVersionKey CompanyName "${NAME}"
VIAddVersionKey LegalCopyright "GNU General Public License v3.0"

Var Existing

!define MUI_ICON "..\assets\App.ico"
!define MUI_WELCOMEFINISHPAGE_BITMAP "welcome.bmp"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TEXT "This will install ${NAME} ${VERSION}, a replacement for the standard Roblox bootstrapper.$\r$\n$\r$\nIt is installed for your user account only and does not need administrator rights.$\r$\n$\r$\nClick Next to continue."
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open ${NAME}"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenApp

!insertmacro MUI_PAGE_WELCOME
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfInstalled
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfInstalled
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_LANGUAGE "English"

Section "${NAME}" SectionApp
  SectionIn RO
SectionEnd

Section "Desktop shortcut" SectionDesktop
SectionEnd

Section "Start menu shortcut" SectionStartMenu
SectionEnd

Section "Anonymous usage statistics" SectionStatistics
SectionEnd

Section "-Install"
  ; a running app cannot be replaced, even if it is one that was uninstalled already
  ${If} ${FileExists} "$INSTDIR\${NAME}.exe"
    ${Do}
      ClearErrors
      FileOpen $1 "$INSTDIR\${NAME}.exe" a
      ${IfNot} ${Errors}
        FileClose $1
        ${Break}
      ${EndIf}
      MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "${NAME} is running. Please close it and Roblox, then try again." /SD IDCANCEL IDRETRY +3
      SetErrorLevel 1
      Abort
    ${Loop}
  ${EndIf}

  StrCpy $2 "-quiet -upgrade"
  ${IfNot} ${SectionIsSelected} ${SectionDesktop}
    StrCpy $2 "$2 -nodesktopshortcut"
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${SectionStartMenu}
    StrCpy $2 "$2 -nostartmenushortcut"
  ${EndIf}
  ${IfNot} ${SectionIsSelected} ${SectionStatistics}
    StrCpy $2 "$2 -noanalytics"
  ${EndIf}

  InitPluginsDir
  SetOutPath "$PLUGINSDIR"
  File "${EXE}"
  DetailPrint "Installing ${NAME}..."
  ClearErrors
  ExecWait '"$PLUGINSDIR\${NAME}.exe" $2 -location "$INSTDIR"' $0
  ${If} ${Errors}
    StrCpy $0 1
  ${EndIf}
  SetOutPath "$TEMP"

  ; the app may have chosen another folder
  ReadRegStr $1 HKCU "${KEY}" "InstallLocation"
  ${If} $0 != 0
  ${OrIf} $1 == ""
  ${OrIfNot} ${FileExists} "$1\${NAME}.exe"
    MessageBox MB_OK|MB_ICONSTOP "${NAME} could not be installed (code $0).$\r$\n$\r$\nFolders like Program Files, OneDrive or the root of a drive cannot be used." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  StrCpy $INSTDIR $1
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SectionApp} "The app itself."
  !insertmacro MUI_DESCRIPTION_TEXT ${SectionDesktop} "Adds ${NAME} to the desktop."
  !insertmacro MUI_DESCRIPTION_TEXT ${SectionStartMenu} "Adds ${NAME} to the start menu."
  !insertmacro MUI_DESCRIPTION_TEXT ${SectionStatistics} "Sends anonymous statistics to corestrap.app. This can be changed in the settings later."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Function .onInit
  ${IfNot} ${AtLeastWin10}
  ${OrIfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "${NAME} needs a 64-bit version of Windows 10 or later." /SD IDOK
    Abort
  ${EndIf}
  ReadRegStr $Existing HKCU "${KEY}" "InstallLocation"
  ${If} $Existing != ""
  ${AndIf} ${FileExists} "$Existing\*.*"
    StrCpy $INSTDIR $Existing
  ${Else}
    StrCpy $Existing ""
  ${EndIf}
FunctionEnd

; an update keeps the folder and the settings
Function SkipIfInstalled
  ${If} $Existing != ""
    Abort
  ${EndIf}
FunctionEnd

Function OpenApp
  Exec '"$INSTDIR\${NAME}.exe"'
FunctionEnd
