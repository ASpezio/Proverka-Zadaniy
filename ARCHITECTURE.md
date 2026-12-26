# Как проходит одна работа

Это карта для первого изменения в коде. [Полная архитектура, схемы и указатель исходников](https://aspezio.github.io/Proverka-Zadaniy/architecture.html) и [пользовательский справочник](https://aspezio.github.io/Proverka-Zadaniy/handbook.html) доступны отдельно.

```text
Файл студента  →  приём и привязка автора/группы/семестра  →  извлечение
                                                                   ↓
Журнал группы  ←  решение преподавателя  ←  ведомость  ←  ответ модели
     ↓                                                         ↑
Excel / Word                                             условие и рубрика
```

**Граница:** модель получает подготовленный материал, а не произвольный доступ к профилю преподавателя. Ответ и запись в журнал не одно и то же: результат может требовать ручной сверки. Подробности и исключения для разрешённого преподавателем автопереноса описаны [в главе проверки](https://aspezio.github.io/Proverka-Zadaniy/checking.html).

| Если меняете… | Начните здесь | Что проверить после изменения |
|---|---|---|
| Окно, ввод, выбор работы | [ui/](ui), [ui/app.js](ui/app.js) | Клавиатуру, обе палитры и соответствующие редакции. |
| Чат о работе | [ui/chat.js](ui/chat.js), [engine/chat](src-tauri/src/engine/chat) | Сохранилась ли связь с версией источника; ошибочная ссылка не становится доказательством. |
| Команду интерфейса | [engine/api.rs](src-tauri/src/engine/api.rs), [app_mode.rs](src-tauri/src/engine/app_mode.rs) | Команда отклоняется в сборке без нужного модуля; неправильные данные не изменили состояние. |
| Очередь или оценивание | [core.rs](src-tauri/src/engine/core.rs), [grader.rs](src-tauri/src/engine/grader.rs), [grading_gate.rs](src-tauri/src/engine/grading_gate.rs) | Изменение результата, спорная оценка, остановка, возобновление и повторная проверка. |
| Форматы работ | [detect.rs](src-tauri/src/engine/detect.rs), [docview.rs](src-tauri/src/engine/docview.rs), [drawio/](src-tauri/src/engine/drawio) | Предпросмотр, извлечение, отказ на неподдерживаемой версии. Красивый снимок не доказывает, что ячейка попала в запрос. |
| Отметки, семестры, импорт | [journal.rs](src-tauri/src/engine/journal.rs), [attestation.rs](src-tauri/src/engine/attestation.rs), [operations.rs](src-tauri/src/engine/operations.rs) | Один студент и одно обозначение ПР в двух семестрах; повторное открытие профиля и корректный откат. |
| Установщик | [tools/editions.ps1](tools/editions.ps1), [release.yml](.github/workflows/release.yml) | Обе специализированные редакции содержат только положенные компоненты; проверка установленных программ на Windows. |

## Нативные ES-модули интерфейса

Переход выполняется по сценариям без сборщика. [index.html](ui/index.html) загружает классическую оболочку, затем [modules/start.mjs](ui/modules/start.mjs) связывает модули до первого обновления состояния. Обработка команд, подтверждений и состояние остаются в оболочке; просмотр документов и графики получают зависимости явно.

| Участок | Новый код |
|---|---|
| Просмотр и редактирование документов | [document-workspace.mjs](ui/modules/checking/document-workspace.mjs), [office-renderer.mjs](ui/modules/checking/office-renderer.mjs), [office-charts.mjs](ui/modules/checking/office-charts.mjs), [word-edits.mjs](ui/modules/checking/word-edits.mjs) |
| Фото и листы | [picture-gallery.mjs](ui/modules/checking/picture-gallery.mjs), [workbook-grid.mjs](ui/modules/checking/workbook-grid.mjs) |
| Текстовый Markdown | [passive-markdown.mjs](ui/modules/passive-markdown.mjs) (просмотр документов и обновлений) |
| Графики журнала | [charts.mjs](ui/modules/journal/charts.mjs) |

[Генератор редакций](tools/prepare_edition_ui.js) сохраняет только импорты и ресурсы соответствующей редакции; [tsconfig](tools/quality/tsconfig.json) перечисляет область строгого checkJs. Большая часть экранов пока остаётся в `app.js`, и проверка типизации не охватывает весь UI. Новые участки тестируются на стенде и в составе каждой редакции, нативная проверка Windows остаётся отдельной.

## Две оболочки, одна предметная логика

В поставке локальный HTML/JS работает в WebView2; Tauri передаёт команды и события между окном и Rust. Чат в обоих режимах работает в одном дочернем WebView с отдельной меткой и ограниченными командами. Перенос между главным и отдельным окном не меняет его полномочия; скрытие останавливает диктовку. В браузерном стенде [tools/devserver](tools/devserver/src/main.rs) подключает тот же модуль Rust и предоставляет тестовый транспорт на loopback. Успех Playwright не доказывает работу Windows-микрофона, системного диалога, подписи EXE или AppContainer.

Полная редакция позволяет выбирать состав видимых модулей. Специализированные `checking-only` и `journal-only` собираются отдельно. Скрыть кнопку недостаточно: метод на стороне ядра должен проверять режим. Данные профиля, включая работы и ключи, в тестовые примеры и issues не копируют.

## Как читать изменения

[Принятые решения](docs/decisions/README.md) объясняют *почему*. [CONTRIBUTING](CONTRIBUTING.md) ведёт от чистого профиля до первого теста. [План](ROADMAP.md) отличает готовую возможность от намерения; [CHANGELOG](CHANGELOG.md) отличает ещё не выпущенную правку от доступного установщика.


## Новые границы и точки входа

- [model_transport.rs](src-tauri/src/model_transport.rs) — общий HTTP-адаптер моделей и диктовки на ureq 3: явная обработка статусов и редиректов, отключение прокси для локального адреса.

- [photo_edit.rs](src-tauri/src/engine/photo_edit.rs) — подготовленная копия фото; версия исходного файла и неизменность оригинала.
- [journal_sqlite.rs](src-tauri/src/engine/journal_sqlite.rs) — отдельная репетиция на копии; [journal_store.rs](src-tauri/src/engine/journal_store.rs) — рабочее хранилище с единственным выбранным источником, атомарным маркером и транзакциями; [структура записей](src-tauri/src/engine/journal_store/records.rs) разделяет данные журнала на таблицы и индексы. Встроенный формат переноса остаётся логическим JSON. SQLite доступен только на локальном диске и для незашифрованного профиля; защищённый JSON не переводится в открытую БД. [ADR](docs/decisions/0003-journal-storage.md).
- [api_journal_sheets.rs](src-tauri/src/engine/api_journal_sheets.rs) — выгрузки журнала; [core_backups.rs](src-tauri/src/engine/core_backups.rs) — резервные копии и отмена.
- [crypto.rs](src-tauri/src/engine/crypto.rs) — проверенные библиотечные примитивы; [diagnostics.rs](src-tauri/src/engine/diagnostics.rs) — локальный минимальный отчёт без автоматической передачи.
- [Структура ответов и интервалы](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-structured-confidence), [изоляция Python](https://aspezio.github.io/Proverka-Zadaniy/platform.html#python-sandbox), [канал диагностики](https://aspezio.github.io/Proverka-Zadaniy/platform.html#local-diagnostic).
