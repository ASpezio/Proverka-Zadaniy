; Общая страница завершения для tools/setup.nsi и сборщика Tauri.
; Выбор действует только на этот запуск. В тихом режиме страница пропускается.
!macro NSIS_HOOK_PREFINISHPAGE
  !insertmacro MUI_FINISHPAGE_INTERFACE
  Var SubjectCheckbox
  Var PreviousRunState
  !define MUI_PAGE_CUSTOMFUNCTION_SHOW ShowSubjectOption
  !ifdef MUI_FINISHPAGE_RUN_FUNCTION
    !undef MUI_FINISHPAGE_RUN_FUNCTION
  !endif
  !define MUI_FINISHPAGE_RUN_FUNCTION LaunchProverka

  Function ShowSubjectOption
    StrCpy $SubjectCheckbox ""
    !ifdef EDITION
      ; В журнале проверка выключена, а при обновлении режим выбирает
      ; существующий профиль. Среду всегда можно установить позже.
      ${If} $Edition == "journal"
      ${OrIf} $Upgrade == 1
      ${OrIf} $HasProfile == 1
        Return
      ${EndIf}
    !endif
    ${If} $mui.FinishPage.Run == ""
      Return
    ${EndIf}
    ${NSD_CreateCheckbox} 120u 128u 195u 42u "Установить среду проверки для математики и программирования (Python + SymPy + pytest)"
    Pop $SubjectCheckbox
    SetCtlColors $SubjectCheckbox "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
    ${NSD_OnClick} $SubjectCheckbox ToggleSubjectOption
    ${NSD_CreateLabel} 120u 171u 195u 20u "Загрузка в приложении через интернет."
    Pop $0
    SetCtlColors $0 "${MUI_TEXTCOLOR}" "${MUI_BGCOLOR}"
  FunctionEnd

  Function ToggleSubjectOption
    Pop $0
    ${NSD_GetState} $SubjectCheckbox $0
    ${If} $0 == ${BST_CHECKED}
      ${NSD_GetState} $mui.FinishPage.Run $PreviousRunState
      ${NSD_Check} $mui.FinishPage.Run
      EnableWindow $mui.FinishPage.Run 0
    ${Else}
      EnableWindow $mui.FinishPage.Run 1
      ${NSD_SetState} $mui.FinishPage.Run $PreviousRunState
    ${EndIf}
  FunctionEnd

  Function LaunchProverka
    StrCpy $0 ${BST_UNCHECKED}
    ${If} $SubjectCheckbox != ""
      ${NSD_GetState} $SubjectCheckbox $0
    ${EndIf}
    !ifdef MAINBINARYNAME
      ; Сохраняем запуск от имени пользователя в стандартном шаблоне Tauri.
      ${If} $0 == ${BST_CHECKED}
        nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" "--install-subject-runtime"
      ${Else}
        Call RunMainBinary
      ${EndIf}
    !else
      ClearErrors
      ${If} $0 == ${BST_CHECKED}
        Exec '"$INSTDIR\${EXE}" --install-subject-runtime'
      ${Else}
        Exec '"$INSTDIR\${EXE}"'
      ${EndIf}
      ${If} ${Errors}
        MessageBox MB_ICONEXCLAMATION "Не удалось запустить приложение. Откройте его вручную. Среду можно установить в настройках, раздел «Предметные модули»."
      ${EndIf}
    !endif
  FunctionEnd
!macroend
