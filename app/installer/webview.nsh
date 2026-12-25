; Installs WebView2, which shows the window of the application, if this computer lacks it.
;
; The small installer of Microsoft comes inside this one, and the build checks who signed it. It
; downloads the rest, checks it, and installs it with the rights of the user, for the user only. The
; section of Tauri would download it instead, and run what comes without looking at it.

; They are other ones in the tests.
!define /ifndef WEBVIEWCLIENT "Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
!define WEBVIEWFILE "$PLUGINSDIR\MicrosoftEdgeWebview2Setup.exe"

Var WebviewResult

; Leaves "yes" or "no" in `$WebviewResult`.
Function FindWebview
  ; Installed for everybody, or for this user. An installation that did not end has version 0.0.0.0.
  ReadRegStr $WebviewResult HKLM "SOFTWARE\WOW6432Node\${WEBVIEWCLIENT}" "pv"
  ${If} $WebviewResult == ""
  ${OrIf} $WebviewResult == "0.0.0.0"
    ReadRegStr $WebviewResult HKCU "Software\${WEBVIEWCLIENT}" "pv"
  ${EndIf}
  ${If} $WebviewResult == ""
  ${OrIf} $WebviewResult == "0.0.0.0"
    StrCpy $WebviewResult "no"
  ${Else}
    StrCpy $WebviewResult "yes"
  ${EndIf}
FunctionEnd

; Goes before the section that installs the application, so that a failure changes nothing.
Section WebView
  Call FindWebview
  ${If} $WebviewResult == "yes"
    Return
  ${EndIf}
  ; A folder that only this process knows, unlike `$TEMP`.
  InitPluginsDir
  File "/oname=${WEBVIEWFILE}" "${WEBVIEW2BOOTSTRAPPERPATH}"
  ${Do}
    DetailPrint "Downloading Microsoft Edge WebView2. This can take a few minutes."
    ClearErrors
    ; Otherwise the page shows the path of the program instead.
    SetDetailsPrint listonly
    ExecWait '"${WEBVIEWFILE}" /silent /install' $0
    SetDetailsPrint both
    ${If} ${Errors}
      StrCpy $0 "not started"
    ${EndIf}
    ; It can end well and leave the work to a program that fails.
    Call FindWebview
    ${If} $WebviewResult == "yes"
      ${ExitDo}
    ${EndIf}
    IntFmt $1 "0x%08X" $0
    ${If} $0 == "not started"
      StrCpy $1 $0
    ${EndIf}
    ; /P asks nothing, and /S takes the answer of /SD.
    ${If} $PassiveMode = 1
    ${OrIf} ${Cmd} `MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "Kryv needs Microsoft Edge WebView2 to show its window. This computer does not have it, and it could not be downloaded from Microsoft (error $1).$\n$\nCheck the Internet connection and try again. Nothing was installed or changed." /SD IDCANCEL IDCANCEL`
      SetErrorLevel 3
      Abort "WebView2 could not be downloaded. Check the Internet connection."
    ${EndIf}
  ${Loop}
SectionEnd
