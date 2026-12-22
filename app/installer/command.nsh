; Installs the `kryv` command next to the application, and keeps its folder in the `PATH` of the
; user if the user wants it there.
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

!define COMMANDFILE "kryv.exe"
; Programs that were running when they were replaced
!define OLDCOMMANDS "kryv-old-*.exe"
!define PATHCHANGED "0"
!define PATHUNCHANGED "2"

!macro CommandFunctions un
  ; Moves a running program out of the way, because Windows cannot delete it. Ending it would also
  ; end what it runs, such as a server started with `kryv run`. Takes the file and the new folder
  ; from the stack, and sets the error flag if it fails.
  Function ${un}MoveAside
    Exch $1
    Exch
    Exch $0
    Push $2
    System::Call 'kernel32::GetTickCount() i .r2'
    ClearErrors
    Rename "$0" "$1\kryv-old-$2.exe"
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

; Reads the choice made in the previous installation. `/NOPATH` is the choice in silent mode.
Function ReadPathChoice
  StrCpy $AddToPath 1
  StrCpy $PreviousCommand 0
  ClearErrors
  ReadRegDWORD $0 HKCU "${UNINSTKEY}" "AddToPath"
  ${IfNot} ${Errors}
    StrCpy $PreviousCommand 1
    StrCpy $AddToPath $0
  ${EndIf}
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/NOPATH" $1
  ${IfNot} ${Errors}
    StrCpy $AddToPath 0
  ${EndIf}
  ClearErrors
FunctionEnd

; Makes room for the new command. Sets the error flag if the old one cannot be replaced.
Function ClearCommand
  Delete "$INSTDIR\${OLDCOMMANDS}"
  Delete "$TEMP\${OLDCOMMANDS}"
  ClearErrors
  Delete "$INSTDIR\${COMMANDFILE}"
  ${If} ${Errors}
    Push "$INSTDIR\${COMMANDFILE}"
    Push "$INSTDIR"
    Call MoveAside
  ${EndIf}
FunctionEnd

; Removes the command from the folder of the previous installation, which was another one.
Function ClearPreviousCommand
  ${If} $PreviousCommand = 1
    Delete "$PreviousDir\${OLDCOMMANDS}"
    ClearErrors
    Delete "$PreviousDir\${COMMANDFILE}"
    ${If} ${Errors}
      Push "$PreviousDir\${COMMANDFILE}"
      Push "$TEMP"
      Call MoveAside
    ${EndIf}
  ${EndIf}
FunctionEnd

; Makes `PATH` match the choice. The new application must already be in `$INSTDIR`.
Function UpdatePath
  WriteRegDWORD HKCU "${UNINSTKEY}" "AddToPath" $AddToPath
  ReadRegStr $PathEntry HKCU "${UNINSTKEY}" "PathEntry"
  ${If} $AddToPath = 0
  ${OrIf} $PathEntry != $INSTDIR
    Call RemovePathEntry
  ${EndIf}
  ${If} $AddToPath = 1
    StrCpy $PathResult ""
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --add-to-path' $PathResult
    ${If} $PathResult == ${PATHCHANGED}
      WriteRegStr HKCU "${UNINSTKEY}" "PathEntry" "$INSTDIR"
      Call AnnouncePath
    ${ElseIf} $PathResult != ${PATHUNCHANGED}
      MessageBox MB_OK|MB_ICONEXCLAMATION "Kryv is installed, but its folder could not be added to PATH, which was not changed.$\n$\nThe kryv command is in $INSTDIR." /SD IDOK
    ${EndIf}
  ${EndIf}
FunctionEnd

; Removes the command. Sets the error flag if it is running and cannot be moved either.
Function un.ClearCommand
  Push $0
  Push $1
  Push $2
  StrCpy $2 0
  FindFirst $0 $1 "$INSTDIR\${OLDCOMMANDS}"
  ${DoWhile} $1 != ""
    ClearErrors
    Delete "$INSTDIR\$1"
    ${If} ${Errors}
      ; The names in the other folder come from the clock.
      Sleep 50
      Push "$INSTDIR\$1"
      Push "$TEMP"
      Call un.MoveAside
      ${IfThen} ${Errors} ${|} StrCpy $2 1 ${|}
    ${EndIf}
    FindNext $0 $1
  ${Loop}
  FindClose $0
  ClearErrors
  Delete "$INSTDIR\${COMMANDFILE}"
  ${If} ${Errors}
    Sleep 50
    Push "$INSTDIR\${COMMANDFILE}"
    Push "$TEMP"
    Call un.MoveAside
    ${IfThen} ${Errors} ${|} StrCpy $2 1 ${|}
  ${EndIf}
  ClearErrors
  ${IfThen} $2 = 1 ${|} SetErrors ${|}
  Pop $2
  Pop $1
  Pop $0
FunctionEnd
