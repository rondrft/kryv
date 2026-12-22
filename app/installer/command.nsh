; Installs the `kryv` command in a folder of its own, and keeps that folder in the `PATH` of the user
; if the user wants it there. The first installers with the command put it next to the application.
;
; The application changes `PATH`, because strings are too short here. Its exit code tells whether it
; did, so that the uninstaller only removes an entry that Setup added.

; Whether to have the command in `PATH`
Var AddToPath
; The entry that an installer added, or empty
Var PathEntry
Var PathResult
; Set if the installation that this one replaces has the command
Var PreviousCommand

; Keeps the choice of the user for the next update
!define CHOICEKEY "Software\${PRODUCTNAME}"

!define COMMANDFILE "kryv.exe"
!define COMMANDDIR "$INSTDIR\bin"
; Programs that were running when they were replaced
!define OLDCOMMANDS "kryv-old-*.exe"
!define PATHCHANGED "0"
!define PATHUNCHANGED "2"

!macro CommandFunctions un
  ; Deletes a program. Windows cannot do it while it runs, so then it is moved out of the way: ending
  ; it would also end what it runs, such as a server started with `kryv run`. Takes the file and the
  ; other folder from the stack, and sets the error flag if it fails.
  Function ${un}DeleteOrMove
    Exch $1
    Exch
    Exch $0
    Push $2
    ClearErrors
    Delete "$0"
    ${If} ${Errors}
      ; The new name comes from the clock, and must not repeat.
      Sleep 50
      System::Call 'kernel32::GetTickCount() i .r2'
      ClearErrors
      Rename "$0" "$1\kryv-old-$2.exe"
    ${EndIf}
    Pop $2
    Pop $0
    Pop $1
  FunctionEnd

  ; Removes the command from a folder. Takes the folder, and the one for the programs that are
  ; running, from the stack. Sets the error flag if one cannot be moved there.
  Function ${un}ClearCommands
    Exch $1
    Exch
    Exch $0
    Push $2
    Push $3
    Push $4
    StrCpy $4 0
    FindFirst $2 $3 "$0\${OLDCOMMANDS}"
    ${DoWhile} $3 != ""
      ${If} $0 == $1
        ; It is already out of the way, and with another name the search could find it again.
        Delete "$0\$3"
      ${Else}
        Push "$0\$3"
        Push "$1"
        Call ${un}DeleteOrMove
        ${IfThen} ${Errors} ${|} StrCpy $4 1 ${|}
      ${EndIf}
      FindNext $2 $3
    ${Loop}
    FindClose $2
    Push "$0\${COMMANDFILE}"
    Push "$1"
    Call ${un}DeleteOrMove
    ${IfThen} ${Errors} ${|} StrCpy $4 1 ${|}
    ClearErrors
    ${IfThen} $4 = 1 ${|} SetErrors ${|}
    Pop $4
    Pop $3
    Pop $2
    Pop $0
    Pop $1
  FunctionEnd

  Function ${un}RemovePathEntry
    ReadRegStr $PathEntry HKCU "${UNINSTKEY}" "PathEntry"
    ${If} $PathEntry != ""
      StrCpy $PathResult ""
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-from-path "$PathEntry"' $PathResult
      ${If} $PathResult == ${PATHCHANGED}
        Call ${un}AnnouncePath
      ${EndIf}
      ${If} $PathResult == ${PATHCHANGED}
      ${OrIf} $PathResult == ${PATHUNCHANGED}
        DeleteRegValue HKCU "${UNINSTKEY}" "PathEntry"
        StrCpy $PathEntry ""
      ${EndIf}
    ${EndIf}
  FunctionEnd

  ; Makes new terminals see the change without signing out.
  Function ${un}AnnouncePath
    SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=2000
  FunctionEnd
!macroend

; Reads the choice of the user: the one in the parameters, or else the one of the last installation. An
; entry that is no longer in `PATH` was removed by the user, and that is a choice too.
Function ReadPathChoice
  StrCpy $AddToPath 1
  StrCpy $PreviousCommand 0
  StrCpy $PathEntry ""
  ${If} $PreviousDir != ""
  ${AndIf} ${FileExists} "$PreviousDir\bin\${COMMANDFILE}"
    StrCpy $PreviousCommand 1
    StrCpy $PathEntry "$PreviousDir\bin"
  ${EndIf}
  ReadRegDWORD $0 HKCU "${CHOICEKEY}" "AddToPath"
  ${If} $0 == ""
    ; The first installers with the command kept the choice here.
    StrCpy $PathEntry ""
    ReadRegDWORD $0 HKCU "${UNINSTKEY}" "AddToPath"
    ${IfThen} $0 != "" ${|} StrCpy $PreviousCommand 1 ${|}
  ${EndIf}
  ${IfThen} $0 != "" ${|} StrCpy $AddToPath $0 ${|}
  ReadRegStr $0 HKCU "${UNINSTKEY}" "PathEntry"
  ${IfThen} $0 != "" ${|} StrCpy $PathEntry $0 ${|}
  ${If} $AddToPath = 1
  ${AndIf} $PathEntry != ""
    ; The installed application may be too old to know this parameter.
    InitPluginsDir
    File "/oname=$PLUGINSDIR\kryv-path.exe" "${MAINBINARYSRCPATH}"
    StrCpy $PathResult ""
    ExecWait '"$PLUGINSDIR\kryv-path.exe" --is-in-path "$PathEntry"' $PathResult
    Delete "$PLUGINSDIR\kryv-path.exe"
    ${IfThen} $PathResult == ${PATHUNCHANGED} ${|} StrCpy $AddToPath 0 ${|}
  ${EndIf}

  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/PATH=" $1
  ${IfNot} ${Errors}
    ${If} $1 == "1"
      StrCpy $AddToPath 1
    ${ElseIf} $1 == "0"
      StrCpy $AddToPath 0
    ${EndIf}
  ${EndIf}
  ClearErrors
  ${GetOptions} $0 "/NOPATH" $1
  ${IfNot} ${Errors}
    StrCpy $AddToPath 0
  ${EndIf}
  ClearErrors
FunctionEnd

; Makes room for the new command. Sets the error flag if the old one cannot be replaced. It goes before
; any new file, because a folder of the previous installation can be one of the new ones.
Function ClearCommand
  CreateDirectory "${COMMANDDIR}"
  Delete "$TEMP\${OLDCOMMANDS}"
  ${If} $PreviousCommand = 1
    ${If} $PreviousDir == $INSTDIR
      Push "$PreviousDir"
      Push "${COMMANDDIR}"
      Call ClearCommands
      ${IfThen} ${Errors} ${|} Return ${|}
    ${Else}
      Push "$PreviousDir"
      Push "$TEMP"
      Call ClearCommands
      Push "$PreviousDir\bin"
      Push "$TEMP"
      Call ClearCommands
      RMDir "$PreviousDir\bin"
    ${EndIf}
  ${EndIf}
  Push "${COMMANDDIR}"
  Push "${COMMANDDIR}"
  Call ClearCommands
FunctionEnd

; Makes `PATH` match the choice. The new application must already be in `$INSTDIR`.
Function UpdatePath
  WriteRegDWORD HKCU "${CHOICEKEY}" "AddToPath" $AddToPath
  DeleteRegValue HKCU "${UNINSTKEY}" "AddToPath"
  ReadRegStr $PathEntry HKCU "${UNINSTKEY}" "PathEntry"
  ${If} $AddToPath = 0
  ${OrIf} $PathEntry != "${COMMANDDIR}"
    Call RemovePathEntry
  ${EndIf}
  ${If} $AddToPath = 1
    StrCpy $PathResult ""
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --add-to-path' $PathResult
    ${If} $PathResult == ${PATHCHANGED}
      WriteRegStr HKCU "${UNINSTKEY}" "PathEntry" "${COMMANDDIR}"
      Call AnnouncePath
    ${ElseIf} $PathResult != ${PATHUNCHANGED}
      ; Without this, the next update would take the missing entry for one that the user removed.
      DeleteRegValue HKCU "${CHOICEKEY}" "AddToPath"
      MessageBox MB_OK|MB_ICONEXCLAMATION "Kryv is installed, but its folder could not be added to PATH, which was not changed.$\n$\nThe kryv command is in ${COMMANDDIR}." /SD IDOK
    ${EndIf}
  ${EndIf}
FunctionEnd

; Removes the command and its folder. Sets the error flag if it is running and cannot be moved.
Function un.ClearCommand
  Push "${COMMANDDIR}"
  Push "$TEMP"
  Call un.ClearCommands
  ${IfNot} ${Errors}
    ; It stays if it has files of the user, and that is not an error.
    RMDir "${COMMANDDIR}"
    ClearErrors
  ${EndIf}
FunctionEnd

; The choice is for updates, so it goes with the program. Other values and keys stay.
Function un.ForgetPathChoice
  DeleteRegValue HKCU "${CHOICEKEY}" "AddToPath"
  DeleteRegKey /ifnosubkeys /ifnovalues HKCU "${CHOICEKEY}"
FunctionEnd
