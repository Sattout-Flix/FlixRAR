; FlixRAR Windows installer (per-user; admin rights are asked only for the Windows 11 menu)
Unicode True
!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "x64.nsh"
!include "FileFunc.nsh"
!include "WinVer.nsh"

!ifndef APP_VERSION
  !define APP_VERSION "1.0.0"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\target\release\FlixRAR-windows-x64-setup.exe"
!endif

!define APP_NAME "FlixRAR"
!define APP_PUBLISHER "Flix"
!define APP_URL "https://github.com/Sattout-Flix/FlixRAR"
!define APP_EXE "flixrar-desktop.exe"
!define UNINSTALL_REG "Software\Microsoft\Windows\CurrentVersion\Uninstall\FlixRAR"

Name "${APP_NAME} ${APP_VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\FlixRAR"
InstallDirRegKey HKCU "${UNINSTALL_REG}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_LANGDLL_ALLLANGUAGES

!define MUI_ICON "..\assets\icon.ico"
!define MUI_UNICON "..\assets\icon.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Arabic"

LangString NAME_Desktop ${LANG_ENGLISH} "Desktop shortcut"
LangString NAME_Desktop ${LANG_ARABIC} "اختصار على سطح المكتب"
LangString NAME_Menu ${LANG_ENGLISH} "Right-click menu"
LangString NAME_Menu ${LANG_ARABIC} "قائمة الزر الأيمن"
LangString NAME_Files ${LANG_ENGLISH} "Open archives with FlixRAR"
LangString NAME_Files ${LANG_ARABIC} "فتح الأرشيفات بـ FlixRAR"
LangString NAME_Win11 ${LANG_ENGLISH} "Windows 11 main menu (asks for admin)"
LangString NAME_Win11 ${LANG_ARABIC} "قائمة ويندوز 11 الرئيسية (تطلب صلاحية المسؤول)"
LangString ERR_Win11 ${LANG_ENGLISH} "The Windows 11 main menu was not added. FlixRAR is still under 'Show more options'."
LangString ERR_Win11 ${LANG_ARABIC} "لم تُضَف قائمة ويندوز 11 الرئيسية. ستجد FlixRAR ضمن «إظهار خيارات أخرى»."

!define PS '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass'

Function .onInit
  ${IfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "FlixRAR needs Windows 10 or Windows 11."
    Abort
  ${EndIf}
  !insertmacro MUI_LANGDLL_DISPLAY
  Call ApplySwitches
FunctionEnd

; A DLL that Explorer still has loaded can be renamed but not overwritten.
!macro ReplaceLoadedDll
  IfFileExists "$INSTDIR\flixrar_shell.dll" 0 +3
    Delete /REBOOTOK "$INSTDIR\flixrar_shell.dll.old"
    Rename "$INSTDIR\flixrar_shell.dll" "$INSTDIR\flixrar_shell.dll.old"
!macroend

Section "!${APP_NAME}" SecCore
  SectionIn RO
  nsExec::ExecToLog 'taskkill /F /IM "${APP_EXE}"'
  ; Windows lets go of the files of a program a moment after it ends.
  Sleep 500

  ; An update brings back no shortcut that was taken away.
  StrCpy $R9 "1"
  ${If} ${FileExists} "$INSTDIR\${APP_EXE}"
  ${AndIfNot} ${FileExists} "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
    StrCpy $R9 "0"
  ${EndIf}

  SetOutPath "$INSTDIR"
  File "..\target\release\flixrar-desktop.exe"
  File "..\target\release\flixrar.exe"
  !insertmacro ReplaceLoadedDll
  File "..\target\release\flixrar_shell.dll"
  File "..\README.md"
  File "..\LICENSE"
  File "..\LICENSE-MIT"
  File "..\NOTICE.md"

  CreateDirectory "$SMPROGRAMS\${APP_NAME}"
  ${If} $R9 == "1"
    CreateShortCut "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
  ${EndIf}
  CreateShortCut "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk" "$INSTDIR\Uninstall.exe"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "${UNINSTALL_REG}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINSTALL_REG}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINSTALL_REG}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${UNINSTALL_REG}" "URLInfoAbout" "${APP_URL}"
  WriteRegStr HKCU "${UNINSTALL_REG}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${UNINSTALL_REG}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL_REG}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${UNINSTALL_REG}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL_REG}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINSTALL_REG}" "EstimatedSize" "$0"
SectionEnd

Section "$(NAME_Desktop)" SecDesktop
  CreateShortCut "$DESKTOP\${APP_NAME}.lnk" "$INSTDIR\${APP_EXE}"
SectionEnd

Section "$(NAME_Menu)" SecMenu
  ExecWait '"$INSTDIR\${APP_EXE}" --register'
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Section "$(NAME_Files)" SecFiles
  ExecWait '"$INSTDIR\${APP_EXE}" --associate'
SectionEnd

!if /FileExists "..\target\release\FlixRAR.ShellExtension.msix"
!define HAVE_WIN11
Section "$(NAME_Win11)" SecWin11
  ${If} ${AtLeastBuild} 22000
    SetOutPath "$INSTDIR"
    File "..\target\release\FlixRAR.ShellExtension.msix"
    File "/oname=FlixRAR.png" "..\assets\logo.png"
    File "register-win11-menu.ps1"
    ${DisableX64FSRedirection}
    nsExec::ExecToLog '${PS} -File "$INSTDIR\register-win11-menu.ps1"'
    Pop $0
    ${EnableX64FSRedirection}
    ${If} $0 != 0
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(ERR_Win11)" /SD IDOK
    ${EndIf}
  ${EndIf}
SectionEnd
!endif

; Switches of the setup window, which runs this silently.
!macro SkipWhen SWITCH SECTION
  ClearErrors
  ${GetOptions} $R0 "${SWITCH}" $R1
  ${IfNot} ${Errors}
    SectionSetFlags ${${SECTION}} 0
  ${EndIf}
!macroend

Function ApplySwitches
  ${GetParameters} $R0
  !insertmacro SkipWhen "/NODESKTOP" SecDesktop
  !insertmacro SkipWhen "/NOMENU" SecMenu
  !insertmacro SkipWhen "/NOFILES" SecFiles
  !ifdef HAVE_WIN11
    !insertmacro SkipWhen "/NOWIN11" SecWin11
  !endif
FunctionEnd

Section "Uninstall"
  nsExec::ExecToLog 'taskkill /F /IM "${APP_EXE}"'
  IfFileExists "$INSTDIR\FlixRAR.ShellExtension.msix" 0 noPackage
    ${DisableX64FSRedirection}
    nsExec::ExecToLog '${PS} -Command "Get-AppxPackage -Name FlixRAR.ShellExtension | Remove-AppxPackage"'
    ${EnableX64FSRedirection}
  noPackage:
  ExecWait '"$INSTDIR\${APP_EXE}" --unregister'
  DeleteRegKey HKCU "Software\FlixRAR"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'

  Delete "$DESKTOP\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\${APP_NAME}.lnk"
  Delete "$SMPROGRAMS\${APP_NAME}\Uninstall ${APP_NAME}.lnk"
  RMDir "$SMPROGRAMS\${APP_NAME}"

  Delete "$INSTDIR\flixrar-desktop.exe"
  Delete "$INSTDIR\flixrar.exe"
  Delete /REBOOTOK "$INSTDIR\flixrar_shell.dll"
  Delete /REBOOTOK "$INSTDIR\flixrar_shell.dll.old"
  Delete "$INSTDIR\FlixRAR.ShellExtension.msix"
  Delete "$INSTDIR\FlixRAR.png"
  Delete "$INSTDIR\register-win11-menu.ps1"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\LICENSE-MIT"
  Delete "$INSTDIR\NOTICE.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALL_REG}"
SectionEnd
