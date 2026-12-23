; Template of the Windows installer, which Tauri fills in and compiles. Adapted from the template
; of Tauri 2.13 (MIT OR Apache-2.0, The Tauri Programme within The Commons Conservancy) for what
; Kryv ships: one 64-bit program for the current user. Compare them when updating Tauri.

Target {{installer_target}}
Unicode true
ManifestDPIAware true
ManifestDPIAwareness PerMonitorV2
SetCompressor /SOLID "{{compression}}"
; Covers the two copies of the application that the installer carries, so that one costs nothing.
SetCompressorDictSize 32

{{#if signed_plugins_path}}
!addplugindir "{{signed_plugins_path}}"
{{else}}
{{#each additional_plugins_paths}}
!addplugindir "{{this}}"
{{/each}}
{{/if}}

!include MUI2.nsh
!include nsDialogs.nsh
!include FileFunc.nsh
!include WinVer.nsh
!include WordFunc.nsh
!include x64.nsh
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"
!include "Win\RestartManager.nsh"

!define TAURIDIR "{{tauri_dir}}"
!define MANUFACTURER "{{manufacturer}}"
!define PRODUCTNAME "{{product_name}}"
!define VERSION "{{version}}"
!define MAINBINARYNAME "{{main_binary_name}}"
!define MAINBINARYSRCPATH "{{main_binary_path}}"
; Built by `beforeBundleCommand`, next to the application
!searchreplace COMMANDSRCPATH "${MAINBINARYSRCPATH}" "${MAINBINARYNAME}.exe" "kryv.exe"
!define BUNDLEID "{{bundle_id}}"
!define SIDEBARIMAGE "{{sidebar_image}}"
!define HEADERIMAGE "{{header_image}}"
!define ESTIMATEDSIZE "{{estimated_size}}"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUKEY "Software\${MANUFACTURER}"
; Read by the WebView2 section of Tauri
!define INSTALLMODE "currentUser"
!define ARCH "{{arch}}"
!define INSTALLWEBVIEW2MODE "{{install_webview2_mode}}"
!define WEBVIEW2INSTALLERARGS "{{webview2_installer_args}}"
!define WEBVIEW2BOOTSTRAPPERPATH "{{webview2_bootstrapper_path}}"
!define WEBVIEW2INSTALLERPATH "{{webview2_installer_path}}"
!define MINIMUMWEBVIEW2VERSION "{{minimum_webview2_version}}"

; Where the application keeps the vault and its settings. Installers before this one also put the
; program in the first folder.
!define VAULTDIR "$LOCALAPPDATA\${PRODUCTNAME}"
!define SETTINGSDIR "$LOCALAPPDATA\${BUNDLEID}"

; Set by /P, which shows the progress and asks nothing. /S shows nothing at all.
Var PassiveMode
; Read by the WebView2 section of Tauri
Var UpdateMode
; The installation that this one replaces, both empty if there is none
Var PreviousDir
Var PreviousVersion
; Set if the user chooses to delete the vault. No argument can set it.
Var DeleteVault
; Folder named by KRYV_HOME, which the uninstaller leaves alone
Var OtherVault
Var WelcomeTitle
Var WelcomeText
Var FinishText
Var Matches

!include "context.nsh"
!include "shell.nsh"
!include "${TAURIDIR}\installer\theme.nsh"
!include "${TAURIDIR}\installer\close.nsh"
!include "${TAURIDIR}\installer\tree.nsh"
!include "${TAURIDIR}\installer\command.nsh"

Name "${PRODUCTNAME}"
Caption "${PRODUCTNAME} Setup"
UninstallCaption "Uninstall ${PRODUCTNAME}"
BrandingText " "
OutFile "{{out_file}}"
RequestExecutionLevel user
; Only tells whether /D= was used; `.onInit` chooses the real folder.
!define NODIR "placeholder\${PRODUCTNAME}"
InstallDir "${NODIR}"
ShowInstDetails nevershow
ShowUninstDetails nevershow
MiscButtonText "Back" "Next" "Cancel" "Close"
InstallButtonText "Install"
SpaceTexts none

VIProductVersion "{{version_with_build}}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME} Setup"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "LegalCopyright" "{{copyright}}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

{{#if uninstaller_sign_cmd}}
!uninstfinalize '{{uninstaller_sign_cmd}}'
{{/if}}

!define MUI_ICON "{{installer_icon}}"
!define MUI_UNICON "{{uninstaller_icon}}"

!insertmacro ThemeFunctions ""
!insertmacro ThemeFunctions "un."
!insertmacro CloseFunctions ""
!insertmacro CloseFunctions "un."
!insertmacro TreeFunctions "un."
!insertmacro CommandFunctions ""
!insertmacro CommandFunctions "un."

; ---------------------------------------------------------------------------- Pages

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowWelcome
!define MUI_WELCOMEPAGE_TITLE "$WelcomeTitle"
!define MUI_WELCOMEPAGE_TEXT "$WelcomeText"
!insertmacro MUI_PAGE_WELCOME

; The licenses stay in one place, the root of the repository.
!tempfile LICENSES
!system 'copy /b "${TAURIDIR}\installer\license.txt" + "${TAURIDIR}\..\LICENSE-MIT" + "${TAURIDIR}\installer\separator.txt" + "${TAURIDIR}\..\LICENSE-APACHE" "${LICENSES}" >nul' = 0
!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW StyleInnerPage
!define MUI_PAGE_HEADER_TEXT "License"
!define MUI_PAGE_HEADER_SUBTEXT "MIT or Apache 2.0, at your option."
!define MUI_LICENSEPAGE_TEXT_TOP "Scroll down to read both licenses."
!define MUI_LICENSEPAGE_TEXT_BOTTOM "Choose I Agree to continue."
!insertmacro MUI_PAGE_LICENSE "${LICENSES}"
!delfile "${LICENSES}"

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowFolder
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE LeaveFolder
!define MUI_PAGE_HEADER_TEXT "Install folder"
!define MUI_PAGE_HEADER_SUBTEXT "Only the program goes here."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Kryv is installed for your user only, without administrator rights.$\r$\n$\r$\nYour vault is kept apart, in ${VAULTDIR}."
!insertmacro MUI_PAGE_DIRECTORY

Page custom ShowCommand LeaveCommand

!define MUI_PAGE_CUSTOMFUNCTION_SHOW StyleInnerPage
!define MUI_PAGE_HEADER_TEXT "Installing"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a few seconds."
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "Installed"
!define MUI_INSTFILESPAGE_FINISHHEADER_SUBTEXT " "
!define MUI_INSTFILESPAGE_ABORTHEADER_TEXT "Not installed"
!define MUI_INSTFILESPAGE_ABORTHEADER_SUBTEXT "Your vault and settings were not changed."
!insertmacro MUI_PAGE_INSTFILES

!define MUI_PAGE_CUSTOMFUNCTION_PRE SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowFinish
!define MUI_FINISHPAGE_NOREBOOTSUPPORT
!define MUI_FINISHPAGE_TITLE "Kryv is ready"
!define MUI_FINISHPAGE_TEXT "$FinishText"
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Open Kryv"
!define MUI_FINISHPAGE_RUN_FUNCTION OpenKryv
!define MUI_FINISHPAGE_SHOWREADME
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Create desktop shortcut"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut
!insertmacro MUI_PAGE_FINISH

UninstPage custom un.ShowChoice un.LeaveChoice

!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.StyleInnerPage
!define MUI_PAGE_HEADER_TEXT "Uninstalling"
!define MUI_PAGE_HEADER_SUBTEXT "This takes a few seconds."
!define MUI_UNINSTFILESPAGE_FINISHHEADER_TEXT "Uninstalled"
!define MUI_UNINSTFILESPAGE_FINISHHEADER_SUBTEXT " "
!define MUI_UNINSTFILESPAGE_ABORTHEADER_TEXT "Not uninstalled"
!define MUI_UNINSTFILESPAGE_ABORTHEADER_SUBTEXT "Your vault and settings were not changed."
!insertmacro MUI_UNPAGE_INSTFILES

!define MUI_PAGE_CUSTOMFUNCTION_PRE un.SkipIfPassive
!define MUI_PAGE_CUSTOMFUNCTION_SHOW un.ShowFinish
!define MUI_FINISHPAGE_NOREBOOTSUPPORT
!define MUI_FINISHPAGE_TITLE "Kryv is uninstalled"
!define MUI_FINISHPAGE_TEXT "$FinishText"
!insertmacro MUI_UNPAGE_FINISH

!insertmacro MUI_LANGUAGE "English"
{{#each language_files}}
!include "{{this}}"
{{/each}}

Function SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function un.SkipIfPassive
  ${IfThen} $PassiveMode = 1 ${|} Abort ${|}
FunctionEnd

Function ShowWelcome
  StrCpy $StyledDialog $mui.WelcomePage
  Call StylePage
  SendMessage $mui.WelcomePage.Title ${WM_SETFONT} $TitleFont 0
FunctionEnd

Function ShowFolder
  Call StyleInnerPage
  ; The frame around the folder is never dark. Without it, the folder goes closer to the text.
  ShowWindow $mui.DirectoryPage.DirectoryBox ${SW_HIDE}
  IntOp $0 72 * $Dpi
  IntOp $0 $0 / 96
  IntOp $1 23 * $Dpi
  IntOp $1 $1 / 96
  IntOp $2 340 * $Dpi
  IntOp $2 $2 / 96
  IntOp $3 90 * $Dpi
  IntOp $3 $3 / 96
  IntOp $4 $2 + $OptionMark
  IntOp $5 $4 + $3
  ; The text would cover it.
  System::Call 'user32::SetWindowPos(p $mui.DirectoryPage.Text, p 0, i 0, i 0, i $5, i $0, i 0x16)'
  System::Call 'user32::SetWindowPos(p $mui.DirectoryPage.Directory, p 0, i 0, i $0, i $2, i $1, i 0x14)'
  System::Call 'user32::SetWindowPos(p $mui.DirectoryPage.BrowseButton, p 0, i $4, i $0, i $3, i $1, i 0x14)'
FunctionEnd

Function LeaveFolder
  ${If} "$INSTDIR" == "${VAULTDIR}"
    MessageBox MB_OK|MB_ICONEXCLAMATION "This folder holds your vault. Choose another one for the program."
    Abort
  ${EndIf}
  Call ClosePrevious
  ${If} $CloseResult == "no"
    MessageBox MB_OK|MB_ICONEXCLAMATION "Kryv could not be closed. Close it and try again."
  ${EndIf}
  ${IfThen} $CloseResult != "yes" ${|} Abort ${|}
FunctionEnd

Var PathOption

Function ShowCommand
  Call SkipIfPassive
  !insertmacro MUI_HEADER_TEXT "Command line" "The kryv command is installed with the application."
  nsDialogs::Create 1018
  Pop $StyledDialog

  ${NSD_CreateCheckBox} 0 4u 100% 10u "Add kryv to PATH"
  Pop $PathOption
  ${NSD_CreateLabel} 13u 17u 280u 28u "New terminals will find the command by its name. It changes the PATH of your user only, and uninstalling Kryv removes it."
  Pop $0
  Call StylePage
  ${If} $IsDark = 1
    SetCtlColors $0 ${MUTED} ${BACKGROUND}
  ${EndIf}
  !insertmacro LabelOption $IsDark $PathOption 13u 4u 280u 10u "Add kryv to PATH" ClickPath
  ${If} $AddToPath = 1
    SendMessage $PathOption ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}
  SendMessage $mui.Button.Next ${WM_SETTEXT} 0 "STR:Install"
  nsDialogs::Show
FunctionEnd

Function ClickPath
  Pop $StyledControl
  SendMessage $PathOption ${BM_CLICK} 0 0
FunctionEnd

Function LeaveCommand
  ${NSD_GetState} $PathOption $0
  ${If} $0 = ${BST_CHECKED}
    StrCpy $AddToPath 1
  ${Else}
    StrCpy $AddToPath 0
  ${EndIf}
FunctionEnd

Function ShowFinish
  StrCpy $StyledDialog $mui.FinishPage
  Call StylePage
  SendMessage $mui.FinishPage.Title ${WM_SETFONT} $TitleFont 0
  !insertmacro LabelOption 1 $mui.FinishPage.Run 133u 90u 180u 10u "Open Kryv" ClickOpen
  !insertmacro LabelOption 1 $mui.FinishPage.ShowReadme 133u 110u 180u 10u "Create desktop shortcut" ClickShortcut
  ; An update does not bring back a shortcut that the user deleted.
  ${If} $PreviousDir != ""
  ${AndIfNot} ${FileExists} "$DESKTOP\${PRODUCTNAME}.lnk"
    SendMessage $mui.FinishPage.ShowReadme ${BM_SETCHECK} ${BST_UNCHECKED} 0
  ${EndIf}
FunctionEnd

Function ClickOpen
  Pop $StyledControl
  SendMessage $mui.FinishPage.Run ${BM_CLICK} 0 0
FunctionEnd

Function ClickShortcut
  Pop $StyledControl
  SendMessage $mui.FinishPage.ShowReadme ${BM_CLICK} 0 0
FunctionEnd

Function OpenKryv
  nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
FunctionEnd

; ---------------------------------------------------------------------------- Install

Function .onInit
  !insertmacro SetContext
  StrCpy $UpdateMode 0
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ${IfNot} ${RunningX64}
    MessageBox MB_OK|MB_ICONSTOP "Kryv needs a 64-bit version of Windows." /SD IDOK
    SetErrorLevel 1
    Quit
  ${EndIf}

  ReadRegStr $PreviousVersion HKCU "${UNINSTKEY}" "DisplayVersion"
  ReadRegStr $PreviousDir HKCU "${UNINSTKEY}" "UninstallString"
  ${If} $PreviousDir != ""
    StrCpy $PreviousDir $PreviousDir -1 1
    ${GetParent} $PreviousDir $PreviousDir
  ${EndIf}

  ${If} $INSTDIR == "${NODIR}"
    StrCpy $INSTDIR "$LOCALAPPDATA\Programs\${PRODUCTNAME}"
    ${If} $PreviousDir != ""
    ${AndIf} $PreviousDir != "${VAULTDIR}"
      StrCpy $INSTDIR $PreviousDir
    ${EndIf}
  ${EndIf}

  Call ReadPathChoice

  StrCpy $WelcomeTitle "Welcome to Kryv"
  StrCpy $FinishText "Kryv ${VERSION} is installed. It stays in the notification area when you close its window."
  StrCpy $0 "Setup installs version ${VERSION} for your user. It needs no administrator rights."
  ${If} $PreviousVersion != ""
    nsis_tauri_utils::SemverCompare "${VERSION}" $PreviousVersion
    Pop $1
    ${If} $1 = -1
      MessageBox MB_OK|MB_ICONSTOP "Kryv $PreviousVersion is already installed, and it is newer than this version, ${VERSION}.$\n$\nAn older version might not understand your vault, so nothing was changed." /SD IDOK
      SetErrorLevel 1
      Quit
    ${ElseIf} $1 = 0
      StrCpy $WelcomeTitle "Reinstall Kryv"
      StrCpy $0 "Version ${VERSION} is already installed and Setup will install it again. Your vault and settings stay as they are."
    ${Else}
      StrCpy $WelcomeTitle "Update Kryv"
      StrCpy $0 "Setup updates version $PreviousVersion to ${VERSION}. Your vault and settings stay as they are."
      StrCpy $FinishText "Kryv is now version ${VERSION}. Your vault and settings are as you left them."
    ${EndIf}
  ${EndIf}
  StrCpy $WelcomeText "Kryv is an encrypted vault for the private files of your projects, such as .env.$\r$\n$\r$\n\
    •   Everything is encrypted on this device.$\r$\n\
    •   Nothing is uploaded.$\r$\n\
    •   There is no telemetry.$\r$\n$\r$\n$0"
FunctionEnd

Function ClosePrevious
  StrCpy $CloseResult "yes"
  ${If} $PreviousDir != ""
    StrCpy $ClosePath "$PreviousDir\${MAINBINARYNAME}.exe"
    Call CloseKryv
  ${EndIf}
  ${If} $CloseResult == "yes"
    StrCpy $ClosePath "$INSTDIR\${MAINBINARYNAME}.exe"
    Call CloseKryv
  ${EndIf}
FunctionEnd

!include "webview2.nsh"

Section Install
  ${If} "$INSTDIR" == "${VAULTDIR}"
    Abort "The install folder holds the vault. Choose another one."
  ${EndIf}
  ; Again, because it may have been opened in the meantime, and not every mode shows the pages.
  Call ClosePrevious
  ${If} $CloseResult != "yes"
    Abort "Kryv is still open. Close it and try again."
  ${EndIf}

  SetOutPath $INSTDIR
  Call ClearCommand
  ${If} ${Errors}
    Abort "The kryv command is running and cannot be replaced. End it and try again."
  ${EndIf}
  File "/oname=${COMMANDDIR}\${COMMANDFILE}" "${COMMANDSRCPATH}"
  FileOpen $0 "${COMMANDDIR}\${COMMANDFILE}" r
  FileSeek $0 0 END $1
  FileClose $0
  IntOp $1 $1 / 1024
  IntOp $1 $1 + ${ESTIMATEDSIZE}
  File "/oname=${MAINBINARYNAME}.exe" "${MAINBINARYSRCPATH}"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKCU "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKCU "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTKEY}" "UninstallString" "$\"$INSTDIR\uninstall.exe$\""
  WriteRegStr HKCU "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"
  WriteRegDWORD HKCU "${UNINSTKEY}" "EstimatedSize" $1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTKEY}" "NoRepair" 1
  ; Written by the installers before this one
  DeleteRegValue HKCU "${UNINSTKEY}" "MainBinaryName"
  DeleteRegKey HKCU "${MANUKEY}\${PRODUCTNAME}"
  DeleteRegKey /ifempty HKCU "${MANUKEY}"
  Call UpdatePath

  ${If} $PreviousDir == ""
    Call CreateStartShortcut
    ; The last page, which offers it, does not appear in these modes.
    ${If} $PassiveMode = 1
    ${OrIf} ${Silent}
      Call CreateDesktopShortcut
    ${EndIf}
  ${ElseIf} $PreviousDir != $INSTDIR
    Push "$SMPROGRAMS\${PRODUCTNAME}.lnk"
    Call MoveShortcut
    Push "$DESKTOP\${PRODUCTNAME}.lnk"
    Call MoveShortcut
    Push "$APPDATA\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\${PRODUCTNAME}.lnk"
    Call MoveShortcut
    ; Only the program: the folder may also hold the vault, and then it stays.
    Delete "$PreviousDir\${MAINBINARYNAME}.exe"
    Delete "$PreviousDir\uninstall.exe"
    RMDir "$PreviousDir"
  ${EndIf}

  ; Makes Windows read the icons again.
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
SectionEnd

Function CreateStartShortcut
  CreateShortcut "$SMPROGRAMS\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$SMPROGRAMS\${PRODUCTNAME}.lnk"
FunctionEnd

Function CreateDesktopShortcut
  CreateShortcut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro SetLnkAppUserModelId "$DESKTOP\${PRODUCTNAME}.lnk"
FunctionEnd

; Points a shortcut to the new folder, if it exists and opens the previous installation.
Function MoveShortcut
  Pop $R0
  ${If} ${FileExists} "$R0"
    !insertmacro IsShortcutTarget "$R0" "$PreviousDir\${MAINBINARYNAME}.exe"
    Pop $Matches
    ${If} $Matches = 1
      !insertmacro SetShortcutTarget "$R0" "$INSTDIR\${MAINBINARYNAME}.exe"
    ${EndIf}
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------------------- Uninstall

Var KeepOption
Var DeleteOption

Function un.onInit
  !insertmacro SetContext
  StrCpy $DeleteVault 0
  ${un.GetParameters} $0
  ClearErrors
  ${un.GetOptions} $0 "/P" $1
  ${IfNot} ${Errors}
    StrCpy $PassiveMode 1
  ${EndIf}
  ReadEnvStr $OtherVault "KRYV_HOME"
  ${If} $OtherVault == "${VAULTDIR}"
    StrCpy $OtherVault ""
  ${EndIf}
FunctionEnd

Function un.ShowChoice
  Call un.SkipIfPassive
  !insertmacro MUI_HEADER_TEXT "Uninstall Kryv" "Choose what happens to your vault."
  nsDialogs::Create 1018
  Pop $StyledDialog

  ${NSD_CreateRadioButton} 0 4u 100% 10u "Keep my vault and settings"
  Pop $KeepOption
  ${NSD_CreateLabel} 13u 17u 280u 20u "They stay in ${VAULTDIR}. If you install Kryv again, it opens the same vault."
  Pop $0
  ${NSD_CreateRadioButton} 0 46u 100% 10u "Delete my vault and settings"
  Pop $DeleteOption
  ${NSD_CreateLabel} 13u 59u 280u 36u "This cannot be undone. Every value stored in Kryv is lost, including the earlier vaults that it set aside when you restored a backup. Backups that you exported are not deleted."
  Pop $1
  ${If} $OtherVault != ""
    ${NSD_CreateLabel} 0 104u 100% 28u "KRYV_HOME is set, so your vault is in $OtherVault. The uninstaller does not touch that folder; delete it yourself if you no longer need it."
    Pop $2
  ${EndIf}

  Call un.StylePage
  ${If} $IsDark = 1
    SetCtlColors $0 ${MUTED} ${BACKGROUND}
    SetCtlColors $1 ${MUTED} ${BACKGROUND}
    ${If} $OtherVault != ""
      SetCtlColors $2 ${MUTED} ${BACKGROUND}
    ${EndIf}
  ${EndIf}
  !insertmacro LabelOption $IsDark $KeepOption 13u 4u 280u 10u "Keep my vault and settings" un.ClickKeep
  !insertmacro LabelOption $IsDark $DeleteOption 13u 46u 280u 10u "Delete my vault and settings" un.ClickDelete
  ${If} $DeleteVault = 1
    SendMessage $DeleteOption ${BM_SETCHECK} ${BST_CHECKED} 0
  ${Else}
    SendMessage $KeepOption ${BM_SETCHECK} ${BST_CHECKED} 0
  ${EndIf}
  SendMessage $mui.Button.Next ${WM_SETTEXT} 0 "STR:Uninstall"
  nsDialogs::Show
FunctionEnd

Function un.ClickKeep
  Pop $StyledControl
  SendMessage $KeepOption ${BM_CLICK} 0 0
FunctionEnd

Function un.ClickDelete
  Pop $StyledControl
  SendMessage $DeleteOption ${BM_CLICK} 0 0
FunctionEnd

Function un.LeaveChoice
  StrCpy $DeleteVault 0
  ${NSD_GetState} $DeleteOption $0
  ${If} $0 = ${BST_CHECKED}
    MessageBox MB_YESNO|MB_ICONEXCLAMATION|MB_DEFBUTTON2 "Delete your vault for good?$\n$\nEverything stored in it is lost and nobody can recover it, not even with the password or the recovery key." /SD IDNO IDYES +2
    Abort
    StrCpy $DeleteVault 1
  ${EndIf}
  StrCpy $ClosePath "$INSTDIR\${MAINBINARYNAME}.exe"
  Call un.CloseKryv
  ${If} $CloseResult == "no"
    MessageBox MB_OK|MB_ICONEXCLAMATION "Kryv could not be closed. Close it and try again."
  ${EndIf}
  ${IfThen} $CloseResult != "yes" ${|} Abort ${|}
FunctionEnd

Function un.ShowFinish
  StrCpy $StyledDialog $mui.FinishPage
  Call un.StylePage
  SendMessage $mui.FinishPage.Title ${WM_SETFONT} $TitleFont 0
FunctionEnd

Section Uninstall
  StrCpy $ClosePath "$INSTDIR\${MAINBINARYNAME}.exe"
  Call un.CloseKryv
  ${If} $CloseResult != "yes"
    Abort "Kryv is still open. Close it and try again."
  ${EndIf}

  Call un.ClearCommand
  ${If} ${Errors}
    Abort "The kryv command is running and cannot be deleted. End it and try again."
  ${EndIf}
  ; The application does it, so it goes first.
  Call un.RemovePathEntry
  Call un.ForgetPathChoice
  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\uninstall.exe"
  SetOutPath $TEMP
  RMDir "$INSTDIR"

  !insertmacro DeleteAppUserModelId
  Push "$SMPROGRAMS\${PRODUCTNAME}.lnk"
  Call un.DeleteShortcut
  Push "$DESKTOP\${PRODUCTNAME}.lnk"
  Call un.DeleteShortcut
  DeleteRegKey HKCU "${UNINSTKEY}"

  ${If} $DeleteVault = 1
    Call un.DeleteVaultFiles
  ${ElseIf} ${FileExists} "${VAULTDIR}\vault.db"
    StrCpy $FinishText "Your vault is still in ${VAULTDIR}. If you install Kryv again, it opens the same vault."
  ${ElseIf} $OtherVault != ""
    StrCpy $FinishText "Your vault is still in $OtherVault."
  ${Else}
    StrCpy $FinishText "There was no vault in ${VAULTDIR}."
  ${EndIf}
SectionEnd

Function un.DeleteShortcut
  Pop $R0
  ${If} ${FileExists} "$R0"
    !insertmacro IsShortcutTarget "$R0" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $Matches
    ${If} $Matches = 1
      !insertmacro UnpinShortcut "$R0"
      Delete "$R0"
    ${EndIf}
  ${EndIf}
FunctionEnd

; Deletes the files that Kryv creates, by name. Anything else in the folder stays.
Function un.DeleteVaultFiles
  ; The key of an unlocked session, which Windows keeps under the id of this installation.
  ClearErrors
  FileOpen $0 "${VAULTDIR}\device" r
  ${IfNot} ${Errors}
    FileRead $0 $1
    FileClose $0
    System::Call 'advapi32::CredDeleteW(w "Kryv/session/$1", i 1, i 0)'
  ${EndIf}

  Delete "${VAULTDIR}\session"
  Delete "${VAULTDIR}\session-*"
  Delete "${VAULTDIR}\device"
  Delete "${VAULTDIR}\vault.db"
  Delete "${VAULTDIR}\vault.db-wal"
  Delete "${VAULTDIR}\vault.db-shm"
  Delete "${VAULTDIR}\replaced-*.db"
  Delete "${VAULTDIR}\replaced-*.db-wal"
  Delete "${VAULTDIR}\replaced-*.db-shm"
  Delete "${VAULTDIR}\incoming-*.db"
  Delete "${VAULTDIR}\incoming-*.db-wal"
  Delete "${VAULTDIR}\incoming-*.db-shm"
  Delete "${VAULTDIR}\before-format-*.db"
  Delete "${VAULTDIR}\before-format-*.partial*"
  Delete "${VAULTDIR}\sync.lock"
  RMDir "${VAULTDIR}"

  ; The browser engine of the application takes a moment to let go of its files.
  ${For} $0 1 20
    Push "${SETTINGSDIR}"
    Call un.RemoveTree
    ${IfNot} ${FileExists} "${SETTINGSDIR}\*.*"
      ${Break}
    ${EndIf}
    Sleep 250
  ${Next}

  StrCpy $FinishText "Your vault and settings were deleted."
  ${If} ${FileExists} "${VAULTDIR}\vault.db"
    StrCpy $FinishText "The vault could not be deleted, because another program is using it. It is still in ${VAULTDIR}."
  ${ElseIf} ${FileExists} "${VAULTDIR}\*.*"
    StrCpy $FinishText "Your vault was deleted. ${VAULTDIR} has other files, which Kryv did not create, so the folder stays."
  ${EndIf}
FunctionEnd
