; Deletes a folder and everything in it. `RMDir /r` follows links and junctions, so it can delete
; files far outside the folder; here a link is removed, never entered.

!define /ifndef FILE_ATTRIBUTE_DIRECTORY 0x10
!define /ifndef FILE_ATTRIBUTE_REPARSE_POINT 0x400
!define /ifndef INVALID_FILE_ATTRIBUTES 0xFFFFFFFF

!macro TreeFunctions un
  ; Takes the folder from the stack.
  Function ${un}RemoveTree
    Exch $0
    Push $1
    Push $2
    Push $3
    System::Call 'kernel32::GetFileAttributesW(w r0) i .r3'
    ${If} $3 = ${INVALID_FILE_ATTRIBUTES}
      Goto done
    ${EndIf}
    IntOp $1 $3 & ${FILE_ATTRIBUTE_REPARSE_POINT}
    ${If} $1 <> 0
      ; Removes the link itself and leaves its target alone.
      RMDir "$0"
      Delete "$0"
      Goto done
    ${EndIf}
    FindFirst $1 $2 "$0\*"
    ${DoWhile} $2 != ""
      ${If} $2 != "."
      ${AndIf} $2 != ".."
        System::Call 'kernel32::GetFileAttributesW(w "$0\$2") i .r3'
        IntOp $3 $3 & ${FILE_ATTRIBUTE_DIRECTORY}
        ${If} $3 <> 0
          Push "$0\$2"
          Call ${un}RemoveTree
        ${Else}
          Delete "$0\$2"
        ${EndIf}
      ${EndIf}
      FindNext $1 $2
    ${Loop}
    FindClose $1
    RMDir "$0"
    done:
    Pop $3
    Pop $2
    Pop $1
    Pop $0
  FunctionEnd
!macroend
