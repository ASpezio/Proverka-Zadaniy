; Установщик «Проверки заданий» (NSIS, собирается в GitHub Actions).
; Два режима:
;   • только для меня — без прав администратора, по умолчанию в %LOCALAPPDATA%\Programs;
;   • для всех пользователей — в Program Files, установщик сам запрашивает права администратора.
; Папку программы и папку данных (задания, работы, журналы) можно выбрать.
; Тихая установка: /S [/ALLUSERS] [/DATA=папка] [/D=папка программы — последним параметром].
; Программа удаления: может сохранить копию данных в «Документы» и удаляет все данные.
Unicode true
!define APP "Проверка заданий"
!define EXE "Проверка заданий.exe"
!define AUMID "com.spezio.proverka"
!define SITE "https://github.com/ASpezio/Proverka-Zadaniy"
!define REGKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\ProverkaZadaniy"
!ifndef VERSION
  !define VERSION "1.0.0"
!endif

Name "${APP}"
OutFile "..\dist\Proverka-Setup.exe"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Spezio · Telegram @ASpezio"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${APP}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "Spezio"
VIAddVersionKey "FileDescription" "Установка — ${APP}"
VIAddVersionKey "LegalCopyright" "Spezio"

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"

Var AllUsers        ; 1 — для всех пользователей
Var IsAdmin         ; 1 — процесс уже с правами администратора
Var DirGiven        ; 1 — папку программы задали параметром /D
Var DataCustom      ; 1 — данные в своей папке
Var DataDir         ; своя папка данных
Var Failed          ; 1 — установка не завершена
; элементы страниц
Var hModeMe
Var hModeAll
Var hDataStd
Var hDataOwn
Var hDataPath
Var hDataBrowse
Var hDataNote
; программа удаления
Var UnAll
Var BackupPath

!define MUI_ICON "..\src-tauri\icons\icon.ico"
!define MUI_UNICON "..\src-tauri\icons\icon.ico"
!define MUI_ABORTWARNING
!define MUI_ABORTWARNING_TEXT "Прервать установку «${APP}»? Приложение не будет установлено."
!define MUI_WELCOMEPAGE_TITLE "Установка «${APP}» ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "Приложение проверяет работы студентов нейросетью, ищет следы ИИ и списывание, собирает ведомость и журнал группы.$\r$\n$\r$\nДальше можно выбрать: для кого установить (только для вас или для всех пользователей компьютера), куда поставить программу и где хранить данные — задания, работы, журналы и настройки."
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_DIRECTORYPAGE_TEXT_TOP "Папка для самой программы (данные хранятся отдельно — их место выбирается на следующем шаге)."
!define MUI_INSTFILESPAGE_FINISHHEADER_TEXT "Готово"
!define MUI_INSTFILESPAGE_FINISHHEADER_SUBTEXT "Приложение установлено."
!define MUI_INSTFILESPAGE_ABORTHEADER_TEXT "Установка не завершена"
!define MUI_INSTFILESPAGE_ABORTHEADER_SUBTEXT "Приложение не установлено. Подробности — в списке выше."
!define MUI_FINISHPAGE_TITLE "«${APP}» установлено"
!define MUI_FINISHPAGE_RUN "$INSTDIR\${EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Запустить приложение"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "Посетить страницу проекта"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION OpenSite
!define MUI_FINISHPAGE_NOREBOOTSUPPORT

!insertmacro MUI_PAGE_WELCOME
Page custom ModePage ModeLeave
!insertmacro MUI_PAGE_COMPONENTS
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE DirLeave
!insertmacro MUI_PAGE_DIRECTORY
Page custom DataPage DataLeave
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE FinishPre
!insertmacro MUI_PAGE_FINISH

!define MUI_UNCONFIRMPAGE_TEXT_TOP "«${APP}» будет удалено с этого компьютера. На следующем шаге можно сохранить копию данных и выбрать, удалять ли сами данные."
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_COMPONENTS
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Russian"

Function OpenSite
  ExecShell "open" "${SITE}"
FunctionEnd

; права администратора у текущего процесса (с учётом UAC: обычный запуск у администратора — «User»)
!macro CheckAdmin RESULT
  StrCpy ${RESULT} 0
  UserInfo::GetAccountType
  Pop $R9
  ${If} $R9 == "Admin"
    ; GetAccountType у неповышенного процесса тоже бывает «Admin» на старых системах — проверяем запись в Program Files
    ClearErrors
    CreateDirectory "$PROGRAMFILES64\proverka-admin-check"
    ${IfNot} ${Errors}
      RMDir "$PROGRAMFILES64\proverka-admin-check"
      StrCpy ${RESULT} 1
    ${EndIf}
  ${EndIf}
!macroend

Function .onInit
  ; установщик 32-битный: без этого записи HKLM уходят в WOW6432Node
  SetRegView 64
  StrCpy $Failed 0
  StrCpy $DataCustom 0
  StrCpy $AllUsers 0
  !insertmacro CheckAdmin $IsAdmin
  ${GetParameters} $R0
  ClearErrors
  ${GetOptions} $R0 "/ALLUSERS" $R1
  ${IfNot} ${Errors}
    StrCpy $AllUsers 1
  ${EndIf}
  ClearErrors
  ${GetOptions} $R0 "/DATA=" $R1
  ${IfNot} ${Errors}
  ${AndIf} $R1 != ""
    StrCpy $DataCustom 1
    StrCpy $DataDir $R1
  ${EndIf}
  ; /D=… задан: NSIS уже положил его в $INSTDIR
  StrCpy $DirGiven 0
  ${If} "$INSTDIR" != "$LOCALAPPDATA\Programs\${APP}"
    StrCpy $DirGiven 1
  ${EndIf}
  ; повторная установка: та же папка, что в прошлый раз
  ${If} $DirGiven == 0
    ReadRegStr $R2 HKLM "${REGKEY}" "InstallLocation"
    ${If} $R2 != ""
    ${AndIf} $AllUsers == 1
      StrCpy $INSTDIR $R2
    ${EndIf}
    ReadRegStr $R2 HKCU "${REGKEY}" "InstallLocation"
    ${If} $R2 != ""
    ${AndIf} $AllUsers == 0
      StrCpy $INSTDIR $R2
    ${EndIf}
  ${EndIf}
  ${If} $AllUsers == 1
    ${If} $IsAdmin == 0
      ${If} ${Silent}
        SetErrorLevel 740
        Abort
      ${EndIf}
      MessageBox MB_ICONEXCLAMATION "Для установки для всех пользователей нужны права администратора. Запустите установщик ещё раз и подтвердите запрос Windows."
      Abort
    ${EndIf}
    Call UseAllUsers
  ${Else}
    SetShellVarContext current
  ${EndIf}
FunctionEnd

Function UseAllUsers
  SetShellVarContext all
  ${If} $DirGiven == 0
    ReadRegStr $R2 HKLM "${REGKEY}" "InstallLocation"
    ${If} $R2 != ""
      StrCpy $INSTDIR $R2
    ${Else}
      StrCpy $INSTDIR "$PROGRAMFILES64\${APP}"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function .onInstFailed
  ${IfNot} ${Silent}
    MessageBox MB_ICONSTOP "Установка не завершена: «${APP}» не установлено.$\r$\n$\r$\nЧаще всего мешает нехватка прав на выбранную папку или антивирус. Попробуйте другую папку или установку для всех пользователей (с правами администратора)."
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------- для кого
Function ModePage
  ; повторный запуск с правами администратора уже знает ответ
  ${If} $AllUsers == 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Для кого установить" "Только для вас или для всех, кто входит в этот компьютер."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateRadioButton} 0 0 100% 14u "Только для меня (права администратора не нужны)"
  Pop $hModeMe
  ${NSD_CreateLabel} 12u 15u -12u 22u "Программа ставится в вашу папку пользователя, значки — только у вас."
  Pop $0
  ${NSD_CreateRadioButton} 0 44u 100% 14u "Для всех пользователей этого компьютера (нужны права администратора)"
  Pop $hModeAll
  ${NSD_CreateLabel} 12u 59u -12u 30u "Программа ставится в Program Files, значки появятся у всех. Windows попросит подтвердить права администратора."
  Pop $0
  ${NSD_Check} $hModeMe
  nsDialogs::Show
FunctionEnd

Function ModeLeave
  ${NSD_GetState} $hModeAll $0
  ${If} $0 == ${BST_CHECKED}
    ${If} $IsAdmin == 1
      StrCpy $AllUsers 1
      Call UseAllUsers
      Return
    ${EndIf}
    ; перезапуск установщика с правами администратора
    ClearErrors
    ExecShell "runas" "$EXEPATH" "/ALLUSERS"
    ${If} ${Errors}
      MessageBox MB_ICONEXCLAMATION "Права администратора не получены — установить для всех пользователей нельзя. Выберите «Только для меня» или запустите установщик от имени администратора."
      Abort
    ${EndIf}
    Quit
  ${EndIf}
  StrCpy $AllUsers 0
  SetShellVarContext current
FunctionEnd

; ---------------------------------------------------------------- папка программы
Function DirLeave
  ; проверка записи: без неё установка «прошла», а файлов нет
  ClearErrors
  CreateDirectory "$INSTDIR"
  FileOpen $0 "$INSTDIR\proverka-write-test.tmp" w
  ${If} ${Errors}
    MessageBox MB_ICONEXCLAMATION "Нет доступа на запись в папку:$\r$\n$INSTDIR$\r$\n$\r$\nВыберите другую папку (например, внутри вашей папки пользователя или на диске D:) или установите для всех пользователей с правами администратора."
    Abort
  ${EndIf}
  FileClose $0
  Delete "$INSTDIR\proverka-write-test.tmp"
FunctionEnd

; ---------------------------------------------------------------- папка данных
Function DataPage
  !insertmacro MUI_HEADER_TEXT "Где хранить данные" "Задания, работы студентов, журналы, результаты проверки и настройки."
  nsDialogs::Create 1018
  Pop $0
  ${If} $AllUsers == 1
    ${NSD_CreateRadioButton} 0 0 100% 14u "У каждого пользователя своя папка (%APPDATA%\proverka) — рекомендуется"
  ${Else}
    ${NSD_CreateRadioButton} 0 0 100% 14u "В папке пользователя (%APPDATA%\proverka) — рекомендуется"
  ${EndIf}
  Pop $hDataStd
  ${NSD_CreateRadioButton} 0 20u 100% 14u "В своей папке:"
  Pop $hDataOwn
  ${If} $DataDir == ""
    StrCpy $DataDir "D:\Проверка заданий — данные"
  ${EndIf}
  ${NSD_CreateDirRequest} 12u 36u -70u 13u "$DataDir"
  Pop $hDataPath
  ${NSD_CreateBrowseButton} -54u 35u 54u 15u "Обзор…"
  Pop $hDataBrowse
  ${NSD_OnClick} $hDataBrowse DataBrowse
  ${If} $AllUsers == 1
    ${NSD_CreateLabel} 0 58u 100% 60u "Своя папка будет общей для всех пользователей этого компьютера: все увидят одни и те же задания, работы и журналы. Если включите шифрование, открыть данные сможет только тот, кто его включил (или с паролем и файлом ключа). Папку и потом можно сменить в приложении: «Настройки → О программе → Сменить папку»."
  ${Else}
    ${NSD_CreateLabel} 0 58u 100% 60u "Удобно, если на диске C: мало места или данные нужно хранить на другом диске. Папку и потом можно сменить в приложении: «Настройки → О программе → Сменить папку». При удалении приложения данные удаляются (можно сохранить копию)."
  ${EndIf}
  Pop $hDataNote
  ${If} $DataCustom == 1
    ${NSD_Check} $hDataOwn
  ${Else}
    ${NSD_Check} $hDataStd
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function DataBrowse
  ${NSD_GetText} $hDataPath $0
  nsDialogs::SelectFolderDialog "Папка для данных «${APP}»" "$0"
  Pop $0
  ${If} $0 != "error"
  ${AndIf} $0 != ""
    ${NSD_SetText} $hDataPath "$0"
    ${NSD_Check} $hDataOwn
    ${NSD_Uncheck} $hDataStd
  ${EndIf}
FunctionEnd

Function DataLeave
  ${NSD_GetState} $hDataOwn $0
  ${If} $0 == ${BST_CHECKED}
    ${NSD_GetText} $hDataPath $DataDir
    StrCpy $1 $DataDir 2 1
    ${If} $DataDir == ""
    ${OrIf} $1 != ":\"
      MessageBox MB_ICONEXCLAMATION "Укажите полный путь к папке, например D:\Проверка заданий — данные"
      Abort
    ${EndIf}
    ClearErrors
    CreateDirectory "$DataDir"
    FileOpen $2 "$DataDir\proverka-write-test.tmp" w
    ${If} ${Errors}
      MessageBox MB_ICONEXCLAMATION "Нет доступа на запись в папку:$\r$\n$DataDir$\r$\n$\r$\nВыберите другую."
      Abort
    ${EndIf}
    FileClose $2
    Delete "$DataDir\proverka-write-test.tmp"
    StrCpy $DataCustom 1
  ${Else}
    StrCpy $DataCustom 0
  ${EndIf}
FunctionEnd

Function FinishPre
  ${If} $Failed == 1
    Abort
  ${EndIf}
FunctionEnd

; ---------------------------------------------------------------- установка
Section "!Приложение" SecMain
  SectionIn RO
  ; запущенное приложение (в том числе из трея) мешает заменить файл
  nsExec::Exec 'taskkill /IM "${EXE}" /F'
  Sleep 600
  SetOutPath "$INSTDIR"
  ClearErrors
  File "/oname=${EXE}" "..\dist\ProverkaZadaniy.exe"
  File "/oname=ИНСТРУКЦИЯ.md" "..\ИНСТРУКЦИЯ.md"
  ${If} ${Errors}
  ${OrIfNot} ${FileExists} "$INSTDIR\${EXE}"
    StrCpy $Failed 1
    DetailPrint "Не удалось записать файлы программы в $INSTDIR"
    Abort "Установка не завершена: не удалось записать файлы программы."
  ${EndIf}
  ClearErrors
  WriteUninstaller "$INSTDIR\Удалить.exe"
  ${If} ${Errors}
    StrCpy $Failed 1
    Abort "Установка не завершена: не удалось записать программу удаления."
  ${EndIf}

  ; папка данных, выбранная здесь: приложение читает data_location.txt рядом с собой
  Delete "$INSTDIR\data_location.txt"
  ${If} $DataCustom == 1
    CreateDirectory "$DataDir"
    ClearErrors
    FileOpen $0 "$INSTDIR\data_location.txt" w
    ${IfNot} ${Errors}
      FileWriteWord $0 0xFEFF
      FileWriteUTF16LE $0 "$DataDir"
      FileClose $0
    ${EndIf}
    ${If} $AllUsers == 1
      ; общая папка: пользователям — право изменять
      nsExec::Exec 'icacls "$DataDir" /grant *S-1-5-32-545:(OI)(CI)M /T /Q'
    ${EndIf}
    DetailPrint "Данные: $DataDir"
  ${EndIf}

  Delete "$INSTDIR\allusers.flag"
  ${If} $AllUsers == 1
    FileOpen $0 "$INSTDIR\allusers.flag" w
    FileClose $0
    WriteRegStr HKLM "${REGKEY}" "DisplayName" "${APP}"
    WriteRegStr HKLM "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKLM "${REGKEY}" "Publisher" "Spezio"
    WriteRegStr HKLM "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKLM "${REGKEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
    WriteRegStr HKLM "${REGKEY}" "URLInfoAbout" "${SITE}"
    WriteRegStr HKLM "${REGKEY}" "HelpLink" "https://t.me/ASpezio"
    WriteRegStr HKLM "${REGKEY}" "UninstallString" '"$INSTDIR\Удалить.exe" /ALLUSERS'
    WriteRegStr HKLM "${REGKEY}" "QuietUninstallString" '"$INSTDIR\Удалить.exe" /ALLUSERS /S'
    WriteRegDWORD HKLM "${REGKEY}" "NoModify" 1
    WriteRegDWORD HKLM "${REGKEY}" "NoRepair" 1
    ; прежняя установка «только для меня» больше не нужна в списке приложений
    DeleteRegKey HKCU "${REGKEY}"
  ${Else}
    WriteRegStr HKCU "Software\Classes\AppUserModelId\${AUMID}" "DisplayName" "${APP}"
    WriteRegStr HKCU "${REGKEY}" "DisplayName" "${APP}"
    WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${REGKEY}" "Publisher" "Spezio"
    WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "$INSTDIR\${EXE},0"
    WriteRegStr HKCU "${REGKEY}" "URLInfoAbout" "${SITE}"
    WriteRegStr HKCU "${REGKEY}" "HelpLink" "https://t.me/ASpezio"
    WriteRegStr HKCU "${REGKEY}" "UninstallString" '"$INSTDIR\Удалить.exe"'
    WriteRegStr HKCU "${REGKEY}" "QuietUninstallString" '"$INSTDIR\Удалить.exe" /S'
    WriteRegDWORD HKCU "${REGKEY}" "NoModify" 1
    WriteRegDWORD HKCU "${REGKEY}" "NoRepair" 1
  ${EndIf}
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  ${If} $AllUsers == 1
    WriteRegDWORD HKLM "${REGKEY}" "EstimatedSize" "$0"
  ${Else}
    WriteRegDWORD HKCU "${REGKEY}" "EstimatedSize" "$0"
  ${EndIf}
SectionEnd

Section "Ярлык на рабочем столе" SecDesktop
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

Section "Ярлык в меню «Пуск»" SecStart
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "Само приложение и инструкция."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Значок «${APP}» на рабочем столе."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStart} "Значок в меню «Пуск» — приложение можно найти поиском Windows."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

; ---------------------------------------------------------------- удаление
Function un.onInit
  SetRegView 64
  StrCpy $UnAll 0
  ${If} ${FileExists} "$INSTDIR\allusers.flag"
    StrCpy $UnAll 1
  ${EndIf}
  ${If} $UnAll == 1
    !insertmacro CheckAdmin $IsAdmin
    ${If} $IsAdmin == 0
      ${If} ${Silent}
        SetErrorLevel 740
        Abort
      ${EndIf}
      ; программа удаления запущена без прав — перезапускаем её с правами администратора
      ClearErrors
      ExecShell "runas" "$INSTDIR\Удалить.exe" "/ALLUSERS"
      ${If} ${Errors}
        MessageBox MB_ICONEXCLAMATION "Приложение установлено для всех пользователей — для удаления нужны права администратора."
      ${EndIf}
      Abort
    ${EndIf}
    SetShellVarContext all
  ${Else}
    SetShellVarContext current
  ${EndIf}
FunctionEnd

Section "un.Сохранить копию данных в «Документы»" UnSecBackup
  ; копию делает само приложение (оно знает, где лежат данные и как их прочитать)
  SetShellVarContext current
  nsExec::Exec 'taskkill /IM "${EXE}" /F'
  Sleep 600
  ; свободное имя: «… копия данных», «… копия данных 2», …
  StrCpy $BackupPath "$DOCUMENTS\Проверка заданий — копия данных"
  StrCpy $1 1
  name_loop:
  ${If} ${FileExists} "$BackupPath.proverka"
  ${OrIf} ${FileExists} "$BackupPath\*.*"
    IntOp $1 $1 + 1
    StrCpy $BackupPath "$DOCUMENTS\Проверка заданий — копия данных $1"
    IntCmp $1 99 0 name_loop
  ${EndIf}
  DetailPrint "Сохраняю копию данных…"
  ExecWait '"$INSTDIR\${EXE}" --backup-data "$BackupPath"' $0
  ${If} ${FileExists} "$BackupPath.proverka"
    DetailPrint "Копия данных: $BackupPath.proverka"
    ${IfNot} ${Silent}
      MessageBox MB_ICONINFORMATION "Копия данных сохранена:$\r$\n$BackupPath.proverka$\r$\n$\r$\nЕё можно загрузить после установки: «Настройки → Перенос: экспорт и импорт → Импорт…». Если было включено шифрование, понадобится код восстановления или файл ключа."
    ${EndIf}
  ${ElseIf} ${FileExists} "$BackupPath\*.*"
    DetailPrint "Копия папки данных: $BackupPath"
    ${IfNot} ${Silent}
      MessageBox MB_ICONINFORMATION "Данные закрыты паролем, поэтому сохранена копия всей папки данных:$\r$\n$BackupPath$\r$\n$\r$\nЧтобы вернуть: «Настройки → О программе → Сменить папку» и выбрать эту папку (понадобится пароль)."
    ${EndIf}
  ${Else}
    DetailPrint "Копию данных сохранить не удалось (код $0)"
    ${IfNot} ${Silent}
      MessageBox MB_YESNO|MB_ICONEXCLAMATION "Не удалось сохранить копию данных. Продолжить удаление (данные будут удалены без копии)?" IDYES +2
      Abort "Удаление прервано: копия данных не сохранена."
    ${EndIf}
  ${EndIf}
  ${If} $UnAll == 1
    SetShellVarContext all
  ${EndIf}
SectionEnd

Section "un.Приложение" UnSecApp
  SectionIn RO
  nsExec::Exec 'taskkill /IM "${EXE}" /F'
  Sleep 600
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}.lnk"
  ; ярлыки могли остаться и от установки в другом режиме
  SetShellVarContext current
  Delete "$DESKTOP\${APP}.lnk"
  Delete "$SMPROGRAMS\${APP}.lnk"
  ${If} $UnAll == 1
    SetShellVarContext all
  ${EndIf}
SectionEnd

Section "un.Удалить все данные: задания, работы, журналы, настройки" UnSecData
  ; данные этого пользователя (и перенесённую или выбранную папку — только свои файлы) удаляет само приложение
  DetailPrint "Удаляю данные…"
  ExecWait '"$INSTDIR\${EXE}" --wipe-data'
  SetShellVarContext current
  RMDir /r "$APPDATA\proverka"
  RMDir /r "$APPDATA\ru.pspu.proverka"
  RMDir /r "$LOCALAPPDATA\${AUMID}"
  ${If} $UnAll == 1
    ; установка для всех: данные остальных пользователей компьютера
    StrCpy $R0 0
    loop_profiles:
      EnumRegKey $R1 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList" $R0
      StrCmp $R1 "" profiles_done
      IntOp $R0 $R0 + 1
      ReadRegStr $R2 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$R1" "ProfileImagePath"
      ExpandEnvStrings $R2 $R2
      StrCmp $R2 "" loop_profiles
      ${If} ${FileExists} "$R2\AppData\Roaming\proverka\*.*"
        DetailPrint "Удаляю данные: $R2\AppData\Roaming\proverka"
        RMDir /r "$R2\AppData\Roaming\proverka"
      ${EndIf}
      RMDir /r "$R2\AppData\Local\${AUMID}"
      Goto loop_profiles
    profiles_done:
    SetShellVarContext all
  ${EndIf}
SectionEnd

Section "-un.Файлы программы"
  ; файл может быть ещё занят (только что закрытая программа, антивирус) — повторяем до 10 раз
  StrCpy $0 0
  del_exe:
  Delete "$INSTDIR\${EXE}"
  IfFileExists "$INSTDIR\${EXE}" 0 del_exe_ok
  IntOp $0 $0 + 1
  IntCmp $0 10 del_exe_ok
  Sleep 500
  Goto del_exe
  del_exe_ok:
  Delete "$INSTDIR\${EXE}.old"
  Delete "$INSTDIR\${EXE}.new"
  Delete "$INSTDIR\ИНСТРУКЦИЯ.md"
  Delete "$INSTDIR\data_location.txt"
  Delete "$INSTDIR\allusers.flag"
  Delete "$INSTDIR\portable.txt"
  Delete "$INSTDIR\Удалить.exe"
  ; без /r: если папку выбрали неудачно (например, D:\), чужие файлы не пострадают
  RMDir "$INSTDIR"
  ${If} $UnAll == 1
    DeleteRegKey HKLM "${REGKEY}"
  ${Else}
    DeleteRegKey HKCU "${REGKEY}"
  ${EndIf}
  DeleteRegKey HKCU "Software\Classes\AppUserModelId\${AUMID}"
SectionEnd

!insertmacro MUI_UNFUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecBackup} "Перед удалением всё — задания, работы, журналы, настройки — сохраняется одним файлом .proverka в «Документы». Его можно загрузить после новой установки."
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecApp} "Сама программа, ярлыки и запись в «Приложениях»."
  !insertmacro MUI_DESCRIPTION_TEXT ${UnSecData} "Задания, работы студентов, журналы, результаты проверки, настройки и файл ключа шифрования. Без этого пункта данные останутся и подхватятся при новой установке."
!insertmacro MUI_UNFUNCTION_DESCRIPTION_END
