; Установщик «Проверки заданий» (NSIS, собирается в GitHub Actions).
; Три разных EXE. Только full содержит оба модуля и даёт выбирать режим.
; Права установки не связаны с вариантом программы:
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

!ifndef EDITION
  !define EDITION "full"
!endif
!if "${EDITION}" == "full"
  OutFile "..\dist\Proverka-Setup.exe"
  !define PAYLOAD "ProverkaZadaniy.exe"
  !define MANUAL "..\ИНСТРУКЦИЯ.md"
  !define BRAND_ICON "..\src-tauri\icons\icon.ico"
  !define SHORTCUT_ICON "$INSTDIR\${EXE}"
  !define TITLE "${APP}"
  !define INTRO "При первой установке выберите, с чем работать: журнал, проверка заданий или все возможности."
  !define DETAILS "Режим можно изменить в настройках без переустановки. При обновлении сохраняются прежний режим и данные."
!else if "${EDITION}" == "journal"
  OutFile "..\dist\Proverka-Journal-Setup.exe"
  !define PAYLOAD "Proverka-Journal.exe"
  !define MANUAL "..\docs\editions\journal.md"
  !define BRAND_ICON "..\src-tauri\icons\journal\icon.ico"
  !define ICON_FILE "Proverka-Journal.ico"
  !define SHORTCUT_ICON "$INSTDIR\${ICON_FILE}"
  !define TITLE "${APP} · Журнал"
  !define INTRO "Только журнал: группы, посещаемость, оценки и ведомости. Модуль проверки работ в этот файл не входит."
!else if "${EDITION}" == "checking"
  OutFile "..\dist\Proverka-Checking-Setup.exe"
  !define PAYLOAD "Proverka-Checking.exe"
  !define MANUAL "..\docs\editions\checking.md"
  !define BRAND_ICON "..\src-tauri\icons\checking\icon.ico"
  !define ICON_FILE "Proverka-Checking.ico"
  !define SHORTCUT_ICON "$INSTDIR\${ICON_FILE}"
  !define TITLE "${APP} · Проверка"
  !define INTRO "Только проверка: задания, работы студентов и отзывы. Журнал в этот файл не входит."
!else
  !error "EDITION: full, journal, checking"
!endif

!ifndef DETAILS
  !define DETAILS "Если приложение уже установлено, этот вариант заменит его. Ваши данные сохранятся. Для работы с обоими модулями установите полную версию поверх этой."
!endif

Name "${TITLE}"
InstallDir "$LOCALAPPDATA\Programs\${APP}"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "Spezio · Telegram @ASpezio"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${TITLE}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "CompanyName" "Spezio"
VIAddVersionKey "FileDescription" "Установка — ${TITLE}"
VIAddVersionKey "LegalCopyright" "Spezio"

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"
!if "${EDITION}" != "journal"
  !include "..\src-tauri\nsis\subject-runtime.nsh"
!endif

Var AllUsers        ; 1 — для всех пользователей
Var IsAdmin         ; 1 — процесс уже с правами администратора
Var DirGiven        ; 1 — папку программы задали параметром /D
Var DataCustom      ; 1 — данные в своей папке
Var DataDir         ; своя папка данных
Var Failed          ; 1 — установка не завершена
Var Edition         ; начальный режим, а не настройка уже существующего профиля
Var Upgrade         ; предыдущая программа или её файлы в папке установки
Var HasProfile      ; существующий профиль, в том числе после удаления программы
Var PreviousDir     ; предыдущая установка той же области (HKCU или HKLM)
Var UserData        ; %APPDATA% пользователя даже при SetShellVarContext all
!if "${EDITION}" == "full"
  Var hFull
  Var hJournal
  Var hChecking
!endif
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

!define MUI_ICON "${BRAND_ICON}"
!define MUI_UNICON "${BRAND_ICON}"
!define MUI_ABORTWARNING
!define MUI_ABORTWARNING_TEXT "Прервать установку «${APP}»? Приложение не будет установлено."
!define MUI_WELCOMEPAGE_TITLE "Установка «${TITLE}» ${VERSION}"
!define MUI_WELCOMEPAGE_TEXT "${INTRO}$\r$\n$\r$\n${DETAILS}"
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
!if "${EDITION}" == "full"
  Page custom EditionPage EditionLeave
!endif
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE FinishPre
!if "${EDITION}" != "journal"
  !insertmacro NSIS_HOOK_PREFINISHPAGE
!endif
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
  StrCpy $Edition "${EDITION}"
  StrCpy $UserData "$APPDATA"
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
  ReadRegStr $0 HKLM "${REGKEY}" "InstallLocation"
  ReadRegStr $1 HKCU "${REGKEY}" "InstallLocation"
  ${If} $DirGiven == 0
  ${AndIf} $1 == ""
  ${AndIf} $0 != ""
  ${AndIf} ${FileExists} "$0\${EXE}"
    ${NSD_Check} $hModeAll
  ${Else}
    ${NSD_Check} $hModeMe
  ${EndIf}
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

; Ищем только признаки профиля. Его настройки (в том числе зашифрованные)
; читает приложение, установщик их никогда не изменяет.
Function CheckProfile
  ${If} ${FileExists} "$R3\profile-mode.txt"
  ${OrIf} ${FileExists} "$R3\settings.json"
  ${OrIf} ${FileExists} "$R3\journal.json"
  ${OrIf} ${FileExists} "$R3\session.json"
  ${OrIf} ${FileExists} "$R3\vault.json"
  ${OrIf} ${FileExists} "$R3\moved_to.txt"
    StrCpy $HasProfile 1
  ${EndIf}
FunctionEnd

Function DetectExisting
  StrCpy $Upgrade 0
  StrCpy $HasProfile 0
  StrCpy $PreviousDir ""
  ${If} ${FileExists} "$INSTDIR\${EXE}"
  ${OrIf} ${FileExists} "$INSTDIR\proverka-mode.txt"
  ${OrIf} ${FileExists} "$INSTDIR\data_location.txt"
  ${OrIf} ${FileExists} "$INSTDIR\portable.txt"
    StrCpy $Upgrade 1
  ${Else}
    ${If} $AllUsers == 1
      ReadRegStr $PreviousDir HKLM "${REGKEY}" "InstallLocation"
    ${Else}
      ReadRegStr $PreviousDir HKCU "${REGKEY}" "InstallLocation"
    ${EndIf}
    ${If} $PreviousDir != ""
    ${AndIf} ${FileExists} "$PreviousDir\${EXE}"
      StrCpy $Upgrade 1
    ${Else}
      StrCpy $PreviousDir ""
    ${EndIf}
  ${EndIf}
  StrCpy $R3 "$UserData\proverka"
  Call CheckProfile
  StrCpy $R3 "$UserData\ru.pspu.proverka"
  Call CheckProfile
  StrCpy $R3 "$INSTDIR\Данные"
  Call CheckProfile
  ${If} $DataCustom == 1
    StrCpy $R3 $DataDir
    Call CheckProfile
  ${EndIf}
  ClearErrors
FunctionEnd

!if "${EDITION}" == "full"
Function EditionPage
  Call DetectExisting
  ${If} $Upgrade == 1
  ${OrIf} $HasProfile == 1
    Abort
  ${EndIf}
  !insertmacro MUI_HEADER_TEXT "Режим работы" "В любой момент можно изменить в настройках без потери данных."
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateRadioButton} 0 0 100% 14u "Полная версия"
  Pop $hFull
  ${NSD_CreateLabel} 12u 16u -12u 24u "Проверка работ и журнал группы вместе. Можно переносить оценки из результатов в журнал."
  Pop $0
  ${NSD_CreateRadioButton} 0 44u 100% 14u "Только журнал"
  Pop $hJournal
  ${NSD_CreateLabel} 12u 60u -12u 24u "Группы, посещаемость, оценки и ведомости. Без настройки нейросети и среды проверки."
  Pop $0
  ${NSD_CreateRadioButton} 0 88u 100% 14u "Только проверка"
  Pop $hChecking
  ${NSD_CreateLabel} 12u 104u -12u 24u "Задания, работы, проверка и отзывы. Без журнала и переноса оценок."
  Pop $0
  ${If} $Edition == "journal"
    ${NSD_Check} $hJournal
  ${ElseIf} $Edition == "checking"
    ${NSD_Check} $hChecking
  ${Else}
    ${NSD_Check} $hFull
  ${EndIf}
  nsDialogs::Show
FunctionEnd

Function EditionLeave
  ${NSD_GetState} $hJournal $0
  ${NSD_GetState} $hChecking $1
  ${If} $0 == ${BST_CHECKED}
    StrCpy $Edition "journal"
  ${ElseIf} $1 == ${BST_CHECKED}
    StrCpy $Edition "checking"
  ${Else}
    StrCpy $Edition "full"
  ${EndIf}
FunctionEnd
!endif

; ---------------------------------------------------------------- папка данных
Function DataPage
  Call DetectExisting
  ${If} $Upgrade == 1
  ${OrIf} $HasProfile == 1
    Abort
  ${EndIf}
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
  ; Проверяем до распаковки EXE: /S не проходит по страницам мастера.
  Call DetectExisting
  ${If} $Upgrade == 1
  ${OrIf} $HasProfile == 1
    ; Это только резервное значение на случай возврата к полной версии.
    ; У отдельной сборки набор функций определяет сам EXE, не маркер.
    StrCpy $Edition "full"
  ${EndIf}
  ${If} $PreviousDir != ""
    ${If} ${FileExists} "$PreviousDir\portable.txt"
    ${OrIf} ${FileExists} "$PreviousDir\Данные\settings.json"
      SetErrorLevel 1
      Abort "Для обновления переносимой установки выберите прежнюю папку программы."
    ${EndIf}
  ${EndIf}
  ; запущенное приложение (в том числе из трея) мешает заменить файл
  nsExec::Exec 'taskkill /IM "${EXE}" /F'
  Sleep 600
  SetOutPath "$INSTDIR"
  ClearErrors
  ; Состав задаётся на этапе компиляции NSIS, не при запуске установщика.
  File "/oname=${EXE}" "..\dist\${PAYLOAD}"
  File "/oname=ИНСТРУКЦИЯ.md" "${MANUAL}"
  !ifdef ICON_FILE
    File "/oname=${ICON_FILE}" "${BRAND_ICON}"
  !endif
  ${If} ${Errors}
  ${OrIfNot} ${FileExists} "$INSTDIR\${EXE}"
    StrCpy $Failed 1
    DetailPrint "Не удалось записать файлы программы в $INSTDIR"
    Abort "Установка не завершена: не удалось записать файлы программы."
  ${EndIf}
  ; У ярлыков разных выпусков разные пути к значкам: Проводник кэширует
  ; иконку по пути, хотя имя установленной программы общее.
  !if "${EDITION}" != "journal"
    Delete "$INSTDIR\Proverka-Journal.ico"
  !endif
  !if "${EDITION}" != "checking"
    Delete "$INSTDIR\Proverka-Checking.ico"
  !endif
  ClearErrors
  WriteUninstaller "$INSTDIR\Удалить.exe"
  ${If} ${Errors}
    StrCpy $Failed 1
    Abort "Установка не завершена: не удалось записать программу удаления."
  ${EndIf}

  ; При смене пути программы переносим только два указателя прежней
  ; установки. Профиль и сами данные остаются на своём месте.
  ${If} $PreviousDir != ""
    ClearErrors
    ${If} ${FileExists} "$PreviousDir\data_location.txt"
      CopyFiles /SILENT /FILESONLY "$PreviousDir\data_location.txt" "$INSTDIR"
    ${EndIf}
    ${If} ${FileExists} "$PreviousDir\proverka-mode.txt"
      CopyFiles /SILENT /FILESONLY "$PreviousDir\proverka-mode.txt" "$INSTDIR"
    ${EndIf}
    ${If} ${Errors}
      SetErrorLevel 1
      Abort "Не удалось сохранить режим и путь к данным. Выберите прежнюю папку программы."
    ${EndIf}
  ${EndIf}
  ; Не удаляем data_location.txt при обновлении, в том числе при /S без /DATA.
  ${If} $Upgrade == 0
  ${AndIf} $DataCustom == 1
    ClearErrors
    CreateDirectory "$DataDir"
    ${If} ${Errors}
      SetErrorLevel 1
      Abort "Не удалось создать папку данных."
    ${EndIf}
    ClearErrors
    FileOpen $0 "$INSTDIR\data_location.txt" w
    ${IfNot} ${Errors}
      FileWriteWord $0 0xFEFF
      FileWriteUTF16LE $0 "$DataDir"
      FileClose $0
    ${EndIf}
    ${If} ${Errors}
      SetErrorLevel 1
      Abort "Не удалось сохранить путь к данным."
    ${EndIf}
    ${If} $AllUsers == 1
      ; общая папка: пользователям — право изменять
      nsExec::Exec 'icacls "$DataDir" /grant *S-1-5-32-545:(OI)(CI)M /T /Q'
    ${EndIf}
    DetailPrint "Данные: $DataDir"
  ${EndIf}

  ; Только начальное значение для нового профиля. При переустановке не
  ; перезаписываем даже до первого запуска программы. ASCII, без BOM.
  ${IfNot} ${FileExists} "$INSTDIR\proverka-mode.txt"
    ClearErrors
    FileOpen $0 "$INSTDIR\proverka-mode.txt" w
    ${IfNot} ${Errors}
      FileWrite $0 "$Edition"
      FileClose $0
    ${EndIf}
    ${If} ${Errors}
      SetErrorLevel 1
      Abort "Не удалось сохранить начальный режим работы."
    ${EndIf}
  ${EndIf}

  Delete "$INSTDIR\allusers.flag"
  ${If} $AllUsers == 1
    FileOpen $0 "$INSTDIR\allusers.flag" w
    FileClose $0
    WriteRegStr HKLM "${REGKEY}" "DisplayName" "${TITLE}"
    WriteRegStr HKLM "${REGKEY}" "Edition" "${EDITION}"
    WriteRegStr HKLM "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKLM "${REGKEY}" "Publisher" "Spezio"
    WriteRegStr HKLM "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKLM "${REGKEY}" "DisplayIcon" "${SHORTCUT_ICON},0"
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
    WriteRegStr HKCU "${REGKEY}" "DisplayName" "${TITLE}"
    WriteRegStr HKCU "${REGKEY}" "Edition" "${EDITION}"
    WriteRegStr HKCU "${REGKEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${REGKEY}" "Publisher" "Spezio"
    WriteRegStr HKCU "${REGKEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${REGKEY}" "DisplayIcon" "${SHORTCUT_ICON},0"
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
  CreateShortcut "$DESKTOP\${APP}.lnk" "$INSTDIR\${EXE}" "" "${SHORTCUT_ICON}" 0
SectionEnd

Section "Ярлык в меню «Пуск»" SecStart
  CreateShortcut "$SMPROGRAMS\${APP}.lnk" "$INSTDIR\${EXE}" "" "${SHORTCUT_ICON}" 0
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
  ClearErrors
  ExecWait '"$INSTDIR\${EXE}" --backup-data "$BackupPath"' $0
  ${If} ${Errors}
  ${OrIf} $0 != 0
  ${OrIfNot} ${FileExists} "$BackupPath\Состав копии.txt"
    DetailPrint "Копию данных сохранить не удалось (код $0)"
    SetErrorLevel 1
    Abort "Удаление прервано: копия данных не сохранена."
  ${EndIf}
  DetailPrint "Копия данных: $BackupPath"
  ${IfNot} ${Silent}
    MessageBox MB_ICONINFORMATION "Копия данных сохранена:$\r$\n$BackupPath$\r$\n$\r$\nПорядок восстановления указан в файле «Состав копии.txt»."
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
  ; Другие профили не входят в резервную копию текущего пользователя.
  ${If} $UnAll == 1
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
  Delete "$INSTDIR\Proverka-Journal.ico"
  Delete "$INSTDIR\Proverka-Checking.ico"
  Delete "$INSTDIR\data_location.txt"
  Delete "$INSTDIR\proverka-mode.txt"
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
