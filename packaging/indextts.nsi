; IndexTTS Windows installer (NSIS)
; 安装到用户目录（不需要管理员）；模型在首次运行时由后端自动下载到 %LOCALAPPDATA%\IndexTTS\models\IndexTTS-2.5。
!include "MUI2.nsh"

!ifndef APPDIR
  !define APPDIR "app"
!endif
!ifndef OUTFILE
  !define OUTFILE "indextts-setup-windows-x64.exe"
!endif

Name "IndexTTS"
OutFile "${OUTFILE}"
InstallDir "$LOCALAPPDATA\Programs\IndexTTS"
InstallDirRegKey HKCU "Software\IndexTTS" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
Unicode true

!define MUI_ABORTWARNING
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "English"

Section "IndexTTS (前端 + 后端服务)" SEC_MAIN
  SetOutPath "$INSTDIR"
  File /r "${APPDIR}\*.*"

  WriteRegStr HKCU "Software\IndexTTS" "InstallDir" "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  CreateShortcut "$SMPROGRAMS\IndexTTS.lnk" "$INSTDIR\indextts-frontend.exe"
  CreateShortcut "$DESKTOP\IndexTTS.lnk" "$INSTDIR\indextts-frontend.exe"
  ; 开机启动（后台托盘 + 自动拉起后端服务）。不需要可删除此快捷方式。
  CreateShortcut "$SMSTARTUP\IndexTTS.lnk" "$INSTDIR\indextts-frontend.exe"
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\IndexTTS.lnk"
  Delete "$DESKTOP\IndexTTS.lnk"
  Delete "$SMSTARTUP\IndexTTS.lnk"
  DeleteRegKey HKCU "Software\IndexTTS"
  RMDir /r "$INSTDIR"
SectionEnd
