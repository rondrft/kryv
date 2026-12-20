; Closes the running application before its program is replaced or deleted.

; Path of the program to close, and whether it is closed: "yes", "no", or "cancel" if the user
; prefers to leave it open.
Var ClosePath
Var CloseResult

; Exit code of the request to close, which is not zero if the application received it and stays open
Var QuitResult

; Number of processes that run `$ClosePath`, or an error
Var RunningSession
Var RunningState


!define /ifndef PROCESS_TERMINATE 0x1
!define /ifndef SYNCHRONIZE 0x100000
!define SIZEOF_RM_PROCESS_INFO 668

!macro CloseFunctions un
  Function ${un}CountRunning
    Push $0
    Push $1
    Push $2
    Push $3
    StrCpy $RunningState 0
    !insertmacro RestartManager_StartSession $RunningSession
    ${If} $RunningSession != ""
      !insertmacro RestartManager_RegisterFile $RunningSession "$ClosePath"
      System::Call 'RSTRTMGR::RmGetList(p $RunningSession, *i .r1, *i 0, p 0, *i .r3) i .r0'
      StrCpy $RunningState $1
      !insertmacro RestartManager_EndSession $RunningSession
    ${EndIf}
    Pop $3
    Pop $2
    Pop $1
    Pop $0
  FunctionEnd

  ; Ends the first process that runs `$ClosePath`. There is only one, because the application does
  ; not start twice.
  Function ${un}EndRunning
    Push $0
    Push $1
    Push $2
    Push $3
    Push $4
    !insertmacro RestartManager_StartSession $RunningSession
    ${If} $RunningSession != ""
      !insertmacro RestartManager_RegisterFile $RunningSession "$ClosePath"
      System::Alloc ${SIZEOF_RM_PROCESS_INFO}
      Pop $4
      System::Call 'RSTRTMGR::RmGetList(p $RunningSession, *i .r1, *i 1r2, p $4, *i .r3) i .r0'
      ${If} $0 = 0
      ${AndIf} $2 = 1
        System::Call '*$4(i .r1)'
        System::Call 'kernel32::OpenProcess(i ${PROCESS_TERMINATE}|${SYNCHRONIZE}, i 0, i r1) p .r2'
        ${If} $2 P<> 0
          System::Call 'kernel32::TerminateProcess(p r2, i 1)'
          System::Call 'kernel32::WaitForSingleObject(p r2, i 5000)'
          System::Call 'kernel32::CloseHandle(p r2)'
        ${EndIf}
      ${EndIf}
      System::Free $4
      !insertmacro RestartManager_EndSession $RunningSession
    ${EndIf}
    Pop $4
    Pop $3
    Pop $2
    Pop $1
    Pop $0
  FunctionEnd

  Function ${un}CloseKryv
    Push $0
    StrCpy $CloseResult "yes"
    ${If} ${FileExists} "$ClosePath"
      Call ${un}CountRunning
      ${If} $RunningState > 0
        ${IfNot} ${Silent}
        ${AndIf} $PassiveMode <> 1
          MessageBox MB_OKCANCEL|MB_ICONINFORMATION "${PRODUCTNAME} is open. It has to close to continue." IDOK +2
          StrCpy $CloseResult "cancel"
        ${EndIf}
        ${If} $CloseResult == "yes"
          ; The old program may not know the argument, so the new one sends the request.
          !if "${un}" == ""
            InitPluginsDir
            File "/oname=$PLUGINSDIR\${MAINBINARYNAME}.exe" "${MAINBINARYSRCPATH}"
            ExecWait '"$PLUGINSDIR\${MAINBINARYNAME}.exe" --quit' $QuitResult
            Delete "$PLUGINSDIR\${MAINBINARYNAME}.exe"
          !else
            ExecWait '"$ClosePath" --quit' $QuitResult
          !endif
          ${If} $QuitResult = 0
            ${For} $0 1 10
              Call ${un}CountRunning
              ${If} $RunningState = 0
                ${Break}
              ${EndIf}
              Sleep 200
            ${Next}
          ${Else}
            ; It is frozen, and Windows would wait almost a minute for it.
            Call ${un}EndRunning
            Call ${un}CountRunning
          ${EndIf}
          ${If} $RunningState > 0
            ; A version that does not know the request.
            !insertmacro RestartManager_StartSession $RunningSession
            ${If} $RunningSession != ""
              !insertmacro RestartManager_RegisterFile $RunningSession "$ClosePath"
              !insertmacro RestartManager_Shutdown $RunningSession
              !insertmacro RestartManager_EndSession $RunningSession
            ${EndIf}
            Call ${un}CountRunning
            ${If} $RunningState > 0
              StrCpy $CloseResult "no"
            ${EndIf}
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
    Pop $0
  FunctionEnd
!macroend
