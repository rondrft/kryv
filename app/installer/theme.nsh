; Dark look of the installer and the uninstaller.
;
; NSIS draws with the standard controls of Windows, which only turn dark through functions that
; Windows does not document. They exist since Windows 10 1903. Older systems, and high contrast,
; keep the standard look; the header and the pages with the sidebar are dark everywhere.

!define BACKGROUND 141416
!define TEXT F5F5F7
!define MUTED A6A6AB
!define FIELD 1F1F22
!define ACCENT 4F8CFF
; The same colors as Windows orders them.
!define BACKGROUND_BGR 0x161414
!define TEXT_BGR 0xF7F5F5
!define FIELD_BGR 0x221F1F
!define ACCENT_BGR 0xFF8C4F

!define DARK_CONTROLS_BUILD 18362
!define /ifndef SPI_GETHIGHCONTRAST 0x42
!define /ifndef HCF_HIGHCONTRASTON 1
!define /ifndef DWMWA_USE_IMMERSIVE_DARK_MODE 20
!define /ifndef PBM_SETBARCOLOR 0x409
!define /ifndef PBM_SETBKCOLOR 0x2001
!define /ifndef EM_SETBKGNDCOLOR 0x443
!define /ifndef EM_SETCHARFORMAT 0x444
!define /ifndef CFM_COLOR 0x40000000
!define /ifndef SCF_ALL 4
!define /ifndef GWL_EXSTYLE -20

!define MUI_BGCOLOR ${BACKGROUND}
!define MUI_TEXTCOLOR ${TEXT}
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_RIGHT
!define MUI_HEADERIMAGE_BITMAP "${HEADERIMAGE}"
!define MUI_HEADERIMAGE_BITMAP_STRETCH "NoStretchNoCrop"
!define MUI_WELCOMEFINISHPAGE_BITMAP "${SIDEBARIMAGE}"
!define MUI_WELCOMEFINISHPAGE_BITMAP_STRETCH "NoStretchNoCropNoAlign"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP "${SIDEBARIMAGE}"
!define MUI_UNWELCOMEFINISHPAGE_BITMAP_STRETCH "NoStretchNoCropNoAlign"
!define MUI_CUSTOMFUNCTION_GUIINIT StyleWindow
!define MUI_CUSTOMFUNCTION_UNGUIINIT un.StyleWindow

Var IsDark
Var Dpi
Var TextFont
Var TitleFont
Var OptionMark
Var StyledDialog
Var StyledControl
Var StyledClass
Var StyledKind

; Extracts the images made for the scale of the screen. The smaller ones are already in place.
!macro ExtractImages scale
  File "/oname=$PLUGINSDIR\modern-wizard.bmp" "${TAURIDIR}\installer\images\sidebar-${scale}.bmp"
  File "/oname=$PLUGINSDIR\modern-header.bmp" "${TAURIDIR}\installer\images\header-${scale}.bmp"
!macroend

; Colors one control. `theme` picks the dark variant of the system theme, if there is one.
!macro StyleControl control theme text background
  System::Call 'uxtheme::#133(p ${control}, i 1)'
  System::Call 'uxtheme::SetWindowTheme(p ${control}, w "${theme}", p 0)'
  SetCtlColors ${control} ${text} ${background}
!macroend

; The pages show some controls again when they open, so hiding them is not enough.
!macro RemoveControl control
  System::Call 'user32::SetWindowPos(p ${control}, p 0, i 0, i 0, i 0, i 0, i 0x16)'
!macroend

!macro ThemeFunctions un
  Function ${un}StyleWindow
    System::Call 'user32::GetDpiForWindow(p $HWNDPARENT) i .s'
    Pop $Dpi
    ${If} $Dpi == error
      StrCpy $Dpi 96
    ${EndIf}
    IntOp $OptionMark $Dpi / 6
    ${If} $Dpi >= 180
      !insertmacro ExtractImages 200
    ${ElseIf} $Dpi >= 156
      !insertmacro ExtractImages 175
    ${ElseIf} $Dpi >= 132
      !insertmacro ExtractImages 150
    ${ElseIf} $Dpi >= 108
      !insertmacro ExtractImages 125
    ${EndIf}
    !insertmacro MUI_LOADANDXALIGNIMAGE $mui.Header.Image "$PLUGINSDIR\modern-header.bmp" Right Leak
    ; The macro counts from where it left the first image, so a larger one would not fit.
    System::Call '*(i, i, i, i) p .s'
    Pop $StyledControl
    System::Call 'user32::GetWindowRect(p $mui.Header.Image, p $StyledControl)'
    System::Call '*$StyledControl(i .s)'
    Pop $StyledKind
    System::Call '*$StyledControl(i, i, i .s)'
    Pop $StyledClass
    IntOp $StyledKind $StyledClass - $StyledKind
    System::Call 'user32::GetClientRect(p $HWNDPARENT, p $StyledControl)'
    System::Call '*$StyledControl(i, i, i .s)'
    Pop $StyledClass
    System::Free $StyledControl
    IntOp $StyledKind $StyledClass - $StyledKind
    System::Call 'user32::SetWindowPos(p $mui.Header.Image, p 0, i $StyledKind, i 0, i 0, i 0, i 0x15)'
    CreateFont $TextFont "Segoe UI" 9 400
    CreateFont $TitleFont "Segoe UI Semibold" 14 600

    !insertmacro RemoveControl $mui.Branding.Text
    !insertmacro RemoveControl $mui.Branding.Background
    ; Lines up the title with the text below it.
    System::Call '*(i, i, i, i) p .s'
    Pop $StyledControl
    System::Call 'user32::GetWindowRect(p $mui.Header.SubText, p $StyledControl)'
    System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p $StyledControl, i 2)'
    System::Call '*$StyledControl(i .s)'
    Pop $StyledKind
    System::Call 'user32::GetWindowRect(p $mui.Header.Text, p $StyledControl)'
    System::Call 'user32::MapWindowPoints(p 0, p $HWNDPARENT, p $StyledControl, i 2)'
    System::Call '*$StyledControl(i, i .s)'
    Pop $StyledClass
    System::Call 'user32::SetWindowPos(p $mui.Header.Text, p 0, i $StyledKind, i $StyledClass, i 0, i 0, i 0x15)'
    System::Free $StyledControl
    SetCtlColors $mui.Header.SubText ${MUTED} ${BACKGROUND}

    StrCpy $IsDark 1
    ${IfNot} ${AtLeastWin10}
      StrCpy $IsDark 0
    ${EndIf}
    ReadRegStr $StyledKind HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
    ${If} $StyledKind < ${DARK_CONTROLS_BUILD}
      StrCpy $IsDark 0
    ${EndIf}
    System::Call '*(i 12, i 0, p 0) p .s'
    Pop $StyledControl
    System::Call 'user32::SystemParametersInfoW(i ${SPI_GETHIGHCONTRAST}, i 12, p $StyledControl, i 0)'
    System::Call '*$StyledControl(i, i .s)'
    Pop $StyledKind
    System::Free $StyledControl
    IntOp $StyledKind $StyledKind & ${HCF_HIGHCONTRASTON}
    ${If} $StyledKind <> 0
      StrCpy $IsDark 0
    ${EndIf}

    ${If} $IsDark = 1
      ; Asks for dark controls in the whole process.
      System::Call 'uxtheme::#135(i 2)'
      System::Call 'dwmapi::DwmSetWindowAttribute(p $HWNDPARENT, i ${DWMWA_USE_IMMERSIVE_DARK_MODE}, *i 1, i 4)'
      SetCtlColors $HWNDPARENT ${TEXT} ${BACKGROUND}
      !insertmacro RemoveControl $mui.Line.Standard
      !insertmacro RemoveControl $mui.Line.FullWindow
      GetDlgItem $StyledControl $HWNDPARENT 1036
      !insertmacro RemoveControl $StyledControl
      !insertmacro StyleControl $mui.Button.Next "DarkMode_Explorer" ${TEXT} ${BACKGROUND}
      !insertmacro StyleControl $mui.Button.Back "DarkMode_Explorer" ${TEXT} ${BACKGROUND}
      !insertmacro StyleControl $mui.Button.Cancel "DarkMode_Explorer" ${TEXT} ${BACKGROUND}
    ${EndIf}
    SendMessage $mui.Button.Next ${WM_SETFONT} $TextFont 0
    SendMessage $mui.Button.Back ${WM_SETFONT} $TextFont 0
    SendMessage $mui.Button.Cancel ${WM_SETFONT} $TextFont 0
    SendMessage $mui.Header.SubText ${WM_SETFONT} $TextFont 0
    CreateFont $StyledControl "Segoe UI Semibold" 10 600
    SendMessage $mui.Header.Text ${WM_SETFONT} $StyledControl 0
  FunctionEnd

  ; Colors the page in `$StyledDialog`.
  Function ${un}StylePage
    ${If} $IsDark = 1
      SetCtlColors $StyledDialog ${TEXT} ${BACKGROUND}
    ${EndIf}
    System::Call 'user32::GetWindow(p $StyledDialog, i 5) p .s'
    Pop $StyledControl
    ${While} $StyledControl P<> 0
      SendMessage $StyledControl ${WM_SETFONT} $TextFont 0
      ${If} $IsDark = 1
        System::Call 'user32::GetClassNameW(p $StyledControl, w .s, i ${NSIS_MAX_STRLEN})'
        Pop $StyledClass
        ${If} $StyledClass == "Static"
          SetCtlColors $StyledControl ${TEXT} ${BACKGROUND}
        ${ElseIf} $StyledClass == "Button"
          !insertmacro StyleControl $StyledControl "DarkMode_Explorer" ${TEXT} ${BACKGROUND}
        ${ElseIf} $StyledClass == "Edit"
          !insertmacro StyleControl $StyledControl "DarkMode_CFD" ${TEXT} ${FIELD}
        ${ElseIf} $StyledClass == "msctls_progress32"
          System::Call 'uxtheme::SetWindowTheme(p $StyledControl, w " ", w " ")'
          SendMessage $StyledControl ${PBM_SETBARCOLOR} 0 ${ACCENT_BGR}
          SendMessage $StyledControl ${PBM_SETBKCOLOR} 0 ${FIELD_BGR}
        ${ElseIf} $StyledClass == "RichEdit20W"
          System::Call 'uxtheme::#133(p $StyledControl, i 1)'
          System::Call 'uxtheme::SetWindowTheme(p $StyledControl, w "DarkMode_Explorer", p 0)'
          ; Its sunken border is always white.
          System::Call 'user32::GetWindowLongW(p $StyledControl, i ${GWL_EXSTYLE}) i .s'
          Pop $StyledKind
          IntOp $StyledKind $StyledKind & 0xFFFFFDFF
          System::Call 'user32::SetWindowLongW(p $StyledControl, i ${GWL_EXSTYLE}, i $StyledKind)'
          System::Call 'user32::SetWindowPos(p $StyledControl, p 0, i 0, i 0, i 0, i 0, i 0x37)'
          SendMessage $StyledControl ${EM_SETBKGNDCOLOR} 0 ${FIELD_BGR}
          System::Call '*(i 92, i ${CFM_COLOR}, i 0, i 0, i 0, i ${TEXT_BGR}, &v68) p .s'
          Pop $StyledKind
          SendMessage $StyledControl ${EM_SETCHARFORMAT} ${SCF_ALL} $StyledKind
          System::Free $StyledKind
        ${EndIf}
      ${EndIf}
      System::Call 'user32::GetWindow(p $StyledControl, i 2) p .s'
      Pop $StyledControl
    ${EndWhile}
  FunctionEnd

  Function ${un}StyleInnerPage
    FindWindow $StyledDialog "#32770" "" $HWNDPARENT
    Call ${un}StylePage
  FunctionEnd
!macroend

; Windows draws the text of dark check boxes and radio buttons in black. This leaves only the mark
; visible and puts the text next to it. The control keeps its text for screen readers.
;
; `is_dark` is whether the page has the dark background, and `clicked` the function that forwards
; the clicks.
!macro LabelOption is_dark control x y width height caption clicked
  System::Call 'user32::SetWindowPos(p ${control}, p 0, i 0, i 0, i $OptionMark, i $OptionMark, i 0x16)'
  ${NSD_CreateLabel} ${x} ${y} ${width} ${height} "${caption}"
  Pop $StyledControl
  SendMessage $StyledControl ${WM_SETFONT} $TextFont 0
  ${If} ${is_dark} = 1
    SetCtlColors $StyledControl ${TEXT} ${BACKGROUND}
  ${EndIf}
  ${NSD_OnClick} $StyledControl ${clicked}
!macroend
