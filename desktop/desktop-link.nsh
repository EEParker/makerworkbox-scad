; Keep Tauri's product name for existing install directories and registry keys.
!define SCAD_LINK "$DESKTOP\Maker Workbox SCAD.lnk"

!macro NSIS_HOOK_PREFINISHPAGE
  !define /redef MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateScadShortcut

  Function CreateScadShortcut
    Call CreateOrUpdateDesktopShortcut
    Call ApplyScadShortcutName
  FunctionEnd

  Function ApplyScadShortcutName
    ; Respect the desktop checkbox and /NS. Migrate only links to this app.
    !insertmacro IsShortcutTarget "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $ShortcutTargetMatches
    ${If} $ShortcutTargetMatches = 1
      IfFileExists "${SCAD_LINK}" 0 create
      !insertmacro IsShortcutTarget "${SCAD_LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
      Pop $ShortcutTargetMatches
      ${If} $ShortcutTargetMatches <> 1
        Return
      ${EndIf}
      create:
      ClearErrors
      CreateShortcut "${SCAD_LINK}" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\scad-shortcut.ico"
      IfErrors done
      !insertmacro SetLnkAppUserModelId "${SCAD_LINK}"
      Delete "$DESKTOP\${PRODUCTNAME}.lnk"
      done:
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Passive installs skip the finish page. Also migrate existing shortcuts.
  Call ApplyScadShortcutName
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    !insertmacro IsShortcutTarget "${SCAD_LINK}" "$INSTDIR\${MAINBINARYNAME}.exe"
    Pop $ShortcutTargetMatches
    ${If} $ShortcutTargetMatches = 1
      !insertmacro UnpinShortcut "${SCAD_LINK}"
      Delete "${SCAD_LINK}"
    ${EndIf}
  ${EndIf}
!macroend
