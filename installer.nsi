Unicode True
!include "MUI2.nsh"
!include "x64.nsh"
!include "WinVer.nsh"
!include "LogicLib.nsh"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\TokenPulse"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
Name "TokenPulse"
OutFile "dist\TokenPulse-Setup-1.1.0-x64.exe"
InstallDir "$LOCALAPPDATA\Programs\TokenPulse"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ManifestDPIAware true
VIProductVersion "1.1.0.0"
VIAddVersionKey "ProductName" "TokenPulse"
VIAddVersionKey "FileDescription" "TokenPulse Setup"
VIAddVersionKey "FileVersion" "1.1.0"
VIAddVersionKey "ProductVersion" "1.1.0"
VIAddVersionKey "LegalCopyright" "TokenPulse contributors"
!define MUI_ICON "app.ico"
!define MUI_UNICON "app.ico"
!define MUI_WELCOMEPAGE_TITLE "安装 TokenPulse"
!define MUI_WELCOMEPAGE_TEXT "TokenPulse 在桌面显示今天的 Token 用量。它只读本机工具记录，无需登录或配置密钥。$\r$\n$\r$\n仅为当前用户安装到 $LOCALAPPDATA\Programs\TokenPulse。升级前请在托盘菜单退出旧版。"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\TokenPulse.exe"
!define MUI_FINISHPAGE_RUN_TEXT "启动 TokenPulse"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"

Function .onInit
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_ICONSTOP "TokenPulse 需要 Windows 10 或更高版本的 64 位系统。" /SD IDOK
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

!macro CheckClosed
  FindWindow $0 "TokenPulse.Native" "TokenPulse"
  ${If} $0 != 0
    MessageBox MB_ICONEXCLAMATION "请先从托盘菜单退出 TokenPulse，再重试。" /SD IDOK
    Abort
  ${EndIf}
!macroend

Section "TokenPulse"
  !insertmacro CheckClosed
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  File "dist\TokenPulse.exe"
  File "使用说明.md"
  File "dist\THIRD-PARTY-NOTICES.txt"
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\TokenPulse.lnk" "$INSTDIR\TokenPulse.exe"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "TokenPulse"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "1.1.0"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\TokenPulse.exe"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
  !insertmacro CheckClosed
  SetRegView 64
  SetShellVarContext current
  ReadRegStr $1 HKCU "${RUNKEY}" "TokenPulse"
  ${If} $1 == '"$INSTDIR\TokenPulse.exe"'
    DeleteRegValue HKCU "${RUNKEY}" "TokenPulse"
  ${EndIf}
  Delete "$SMPROGRAMS\TokenPulse.lnk"
  Delete "$INSTDIR\TokenPulse.exe"
  Delete "$INSTDIR\使用说明.md"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNKEY}"
SectionEnd
