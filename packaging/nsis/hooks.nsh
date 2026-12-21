; Additions to Tauri's installer template (tauri.conf.json: `installerHooks`).
; Tauri inserts these macros at fixed places; the template already removes the
; program, shortcuts, the autostart entry and - with the checkbox ticked - the
; WebView data in %LOCALAPPDATA%.

!define MANATRAY_RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define MANATRAY_APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

; --- Installer: "Start with Windows" on the last page ------------------------

Var AutostartCheckbox

!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishPageShow
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishPageLeave

  ; Third checkbox below Tauri's "run" and "desktop shortcut". Ticked only if
  ; autostart is already on, so nothing starts with Windows without being asked.
  Function FinishPageShow
    ${NSD_CreateCheckbox} 120u 130u 195u 10u "$(startWithWindows)"
    Pop $AutostartCheckbox
    SetCtlColors $AutostartCheckbox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    ReadRegStr $0 HKCU "${MANATRAY_RUN}" "${PRODUCTNAME}"
    ${If} $0 != ""
      ${NSD_Check} $AutostartCheckbox
    ${EndIf}
  FunctionEnd

  ; Same format as the switch in the app (auto-launch crate): quoted path.
  Function FinishPageLeave
    ${NSD_GetState} $AutostartCheckbox $0
    ReadRegStr $1 HKCU "${MANATRAY_RUN}" "${PRODUCTNAME}"
    ${If} $0 == ${BST_CHECKED}
      ${If} $1 == ""
        WriteRegStr HKCU "${MANATRAY_RUN}" "${PRODUCTNAME}" '"$INSTDIR\${MAINBINARYNAME}.exe"'
        ; Forget an old "disabled" from the Windows settings: just asked for it.
        DeleteRegValue HKCU "${MANATRAY_APPROVED}" "${PRODUCTNAME}"
      ${EndIf}
    ${ElseIf} $1 != ""
      DeleteRegValue HKCU "${MANATRAY_RUN}" "${PRODUCTNAME}"
    ${EndIf}
  FunctionEnd
!macroend

; --- Uninstaller ---------------------------------------------------------------

!macro NSIS_HOOK_PREUNINSTALL
  ; Checkbox "also delete settings and saved keys" (or /DELETEAPPDATA), and not
  ; an update: let ManaTray remove its data while the program still exists.
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    ; Close the running app first, otherwise it could write its settings again.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ClearErrors
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-all-data' $0
    ${If} ${Errors}
    ${OrIf} $0 <> 0
      DetailPrint "$(dataLeft)"
      ; /SD IDOK: no message box in silent mode.
      MessageBox MB_OK|MB_ICONEXCLAMATION "$(dataLeft)" /SD IDOK
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; The template removes the Run entry; this is Windows' on/off state for it.
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${MANATRAY_APPROVED}" "${PRODUCTNAME}"
  ${EndIf}
!macroend
