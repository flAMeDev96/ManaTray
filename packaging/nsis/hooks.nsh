; Additions to Tauri's installer template (tauri.conf.json: `installerHooks`).
; Tauri inserts these macros at fixed places; the template already removes the
; program, shortcuts, the autostart entry and - with the checkbox ticked - the
; WebView data in %LOCALAPPDATA%.

!define MANATRAY_RUN "Software\Microsoft\Windows\CurrentVersion\Run"
!define MANATRAY_APPROVED "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"

; Name of the autostart entry. ${PRODUCTNAME} is only defined after this file.
!define MANATRAY_NAME "ManaTray"

; --- Installer: "Start with Windows" on the last page ------------------------

Var AutostartWasOn
Var AutostartCheckbox
Var AutostartChoice
Var AutostartBuffer

; Remember the setting before any page is shown: when upgrading, the installer
; can run the previous uninstaller first, and that deletes the entry.
!define MUI_CUSTOMFUNCTION_GUIINIT ManaTrayGuiInit
Function ManaTrayGuiInit
  StrCpy $AutostartWasOn 0
  ReadRegStr $AutostartChoice HKCU "${MANATRAY_RUN}" "${MANATRAY_NAME}"
  ${If} $AutostartChoice == ""
    Return
  ${EndIf}
  StrCpy $AutostartWasOn 1
  ; Turned off under Windows Settings -> Startup? The first byte is then odd.
  ; RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_BINARY = 8, ...)
  System::Alloc 16
  Pop $AutostartBuffer
  System::Call 'advapi32::RegGetValueW(p 0x80000001, w "${MANATRAY_APPROVED}", w "${MANATRAY_NAME}", i 8, p 0, p $AutostartBuffer, *i 16) i .s'
  Pop $AutostartChoice
  ${If} $AutostartChoice = 0
    System::Call '*$AutostartBuffer(&i1 .s)'
    Pop $AutostartChoice
    IntOp $AutostartChoice $AutostartChoice & 1
    ${If} $AutostartChoice = 1
      StrCpy $AutostartWasOn 0
    ${EndIf}
  ${EndIf}
  System::Free $AutostartBuffer
FunctionEnd

!macro NSIS_HOOK_PREFINISHPAGE
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishPageShow
  !define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishPageLeave

  ; Third checkbox below Tauri's "run" and "desktop shortcut". Ticked only if
  ; autostart was already on, so nothing starts with Windows without being asked.
  Function FinishPageShow
    ${NSD_CreateCheckbox} 120u 130u 195u 10u "$(startWithWindows)"
    Pop $AutostartCheckbox
    SetCtlColors $AutostartCheckbox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    ${If} $AutostartWasOn = 1
      ${NSD_Check} $AutostartCheckbox
    ${EndIf}
  FunctionEnd

  Function FinishPageLeave
    ${NSD_GetState} $AutostartCheckbox $AutostartChoice
    ${If} $AutostartChoice == ${BST_CHECKED}
      ; Always write the current path (the folder may have changed), in the same
      ; format as the switch in the app: quoted.
      WriteRegStr HKCU "${MANATRAY_RUN}" "${MANATRAY_NAME}" '"$INSTDIR\${MAINBINARYNAME}.exe"'
      ; Forget an old "off" from the Windows settings: just asked for it.
      DeleteRegValue HKCU "${MANATRAY_APPROVED}" "${MANATRAY_NAME}"
    ${Else}
      DeleteRegValue HKCU "${MANATRAY_RUN}" "${MANATRAY_NAME}"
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
    Push $0
    ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --remove-all-data' $0
    ${If} ${Errors}
    ${OrIf} $0 <> 0
      DetailPrint "$(dataLeft)"
      ; Exit code for scripts that start the uninstaller with "_?=<folder>" (without
      ; that, it runs as a copy and the caller does not see it). A message only if
      ; someone is there to read it (/SD IDOK: none in silent mode).
      SetErrorLevel 2
      ${If} $PassiveMode <> 1
        MessageBox MB_OK|MB_ICONEXCLAMATION "$(dataLeft)" /SD IDOK
      ${EndIf}
    ${EndIf}
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; The template removes the Run entry; this is Windows' on/off state for it.
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${MANATRAY_APPROVED}" "${MANATRAY_NAME}"
  ${EndIf}
!macroend
