# AGENTS.md: памятка для ИИ-ассистентов, работающих с проектом

Пользовательская инструкция находится в `ИНСТРУКЦИЯ.md`. Здесь описано, как устроен код и как его безопасно менять.

## Назначение
Настольное приложение (Windows, Tauri 2 + Rust) для автоматической проверки практических работ студентов любых направлений (СПО-9, СПО-11, специалитет, бакалавриат, магистратура) локальной или облачной LLM. В заданиях есть скрытые анти-ИИ ловушки (белый текст 1 пт), приложение ищет их следы в работах и умеет автоматически ставить «2» за ИИ и списывание.

## Архитектура
```
ui/ (vanilla JS)  ──invoke("api",{method,payload})──►  src-tauri/src/main.rs
                                                        │  spawn_blocking
                                                        ▼
                                           engine::api::dispatch(method, json)
                                                        │
engine::core::Core — состояние, правила, сессия
  grader.rs
    ├─ mcp::McpClient ── JSON-RPC внутри процесса ──► mcp::McpServer ──► Core
    │    └─ subject::run
    │         ├─ hub.rs ── stdio ──► локальные MCP-плагины
    │         ├─ excel.rs ──► пересчёт формул в памяти
    │         ├─ access.rs ──► tools/subject/access.ps1 и runner.py
    │         └─ subject_runtime.rs + subject_windows.rs ──► runner.py
    └─ llm.rs (Ollama / OpenAI-совместимые / Anthropic) ──► http::HttpClient

События ядро → UI: "progress", "run_state", "log", "mcp" (payload — JSON-строка).
```

### Ключевой инвариант: ядро без внешних зависимостей
`src-tauri/src/engine/*` использует **только std**: свой JSON (`json.rs`), DEFLATE и ZIP (`zip.rs`), XML-токенизатор и чтение DOCX/ODT/RTF/DOC (`docx.rs`), генерацию DOCX/XLSX (`report.rs`). Благодаря этому ядро собирается и тестируется без Tauri и без доступа к crates.io:
```
cd tools/devserver
cargo test                         # юнит-тесты ядра
cargo run --release -- check "<папка_заданий>" "<папка_работ>"   # разбор + автопроверки
cargo run --release -- serve 8765 ../../ui                       # UI в браузере, API по HTTP
cargo run --release -- mcp                                       # MCP по stdio
python ../mock_llm.py 18080        # имитация LLM (OpenAI-совместимый /v1 и Ollama /api)
```
Внешние крейты есть **только** в `main.rs`: `tauri`, `tauri-plugin-dialog`, `tauri-plugin-single-instance`, `ureq` (HTTPS). Не тащите их в `engine`.

### Предметная среда, экзамен и перенос

* Встроенный `tools/subject/runner.py` читает `job.json`. Режим `probe` проверяет среду, `math` сравнивает формулы через SymPy, `pytest` и `script` выполняют проверки преподавателя. Флаг `--worker` выделен для решения студента. В режиме `access` функция `access_read` читает временную копию базы через pyodbc и возвращает данные в `result.json`.
* В `subject_runtime.rs` ищите реальный `python.exe` только в проверенной версии WinPython или её временной папке. Учитывайте вложенные каталоги и прежнее расположение в корне. Сигнал `--install-subject-runtime` забирайте после завершения или закрытия мастера, а при смене папки передавайте дальше при перезапуске.
* В `subject_windows.rs` Rust запускает тесты и решение в разных профилях AppContainer без сетевых возможностей, каждый со своим Job Object и временным каталогом. Общий срок выполнения — 3 секунды. Не запускайте решение в интерпретаторе pytest или при недоступности изоляции. В папку воркера попадают только раннер и `solution.py`. Воркер проверяет AST до выполнения. Доступ к файлам тестов и итоговым счётчикам есть только у процесса преподавателя. Модуль-посредник `solution` передаёт вызовы функций по stdin/stdout через ограниченные по размеру строки JSON. Не десериализуйте переданный код или pickle. Блокировки и сбои отправляйте на ручной разбор.
* Проверяйте протокол командой `python -B tools/subject/test_runner.py` с установленными пакетами из `tools/subject/packages.txt`. В `tools/devserver` команда `cargo test --release verify_local_packages -- --ignored` с `PV_SUBJECT_ARCHIVES` проверяет распаковку, на Windows также проверяет запуск, разделение прав и таймаут.
* В `validation.rs` у экзамена три режима `check`. Значение `exact` по умолчанию сохраняет сверку по номерам, `algebra` использует локальную SymPy и исключает неопределённые ответы из процента, `judge` передаёт ключ и решение арбитру отдельным запросом. Экзаменуемой модели ключ не отправляйте. Сохраняйте метод, арбитра, статус и комментарий в отчёте. Сравнивайте прогоны только при совпадении набора, метода и арбитра. Журнал и оценки стенд не меняет.
* В `transfer.rs` отсутствие `parts.encrypt` означает настройку хранилища. Открытый `.proverka` — ZIP. Для пакета с ключами API шифрование обязательно. Ручной зашифрованный экспорт получает независимый код. Автокопии следуют хранилищу. Запрашивайте код или файл ключа только для пакетов с заголовком `PVP1`, сохраняя совместимость с прежними копиями.

## Файлы ядра

Карта `src-tauri/src/engine/` для версии 2.1.0. Пути к внешним скриптам указаны от корня репозитория.

| Файл | Что делает |
|---|---|
| `mod.rs` | Объявления модулей ядра. `subject_windows` подключается только на Windows |
| `settings.rs` | Настройки по умолчанию и слияние с ранее сохранёнными значениями |
| `json.rs` | `Json` enum, `parse`, `to_string/pretty`, `extract_object` (достаёт JSON из ответа модели с учётом блоков Markdown, `<think>`, висячих запятых и обрывов) |
| `zip.rs` | чтение ZIP (stored/deflate, собственный inflate), запись ZIP (stored, CRC32) |
| `docx.rs` | извлечение текста (диспетчер `extract`: docx/odt/rtf/doc/html/txt, xlsx/pptx → `office.rs`, фото → `needs_images`, pdf → `needs_pdf`); скрытый текст оборачивается маркерами `\u{E000}…\u{E001}`; `visible_of`, `hidden_of`; таблицы → строки `a \| b \| c` |
| `text.rs` | CP1251, нормализация, `contains_phrase`, `find_variant` («Вариант 12», «В20», «Варинт»), `find_variant_word` (только словом: «Вариант 5», «5 вариант» — для всего текста), `find_variant_in_name` (имя файла: ещё «14В», «11 В», «27ВАР», «ВР11»), `find_work_code` («ПР2») |
| `roster.rs` | разбор списка группы (`parse`: нумерация, таблицы «ФИО \| Вариант», строки Excel «Строка N — B: …», «— вариант 3»), `SYSTEM_VISION_ROSTER` для фото списка |
| `assign.rs` | наборы заданий (по коду ПРn): деление на варианты по строке «Вариант N», ключи ответов, строка «ИИ», вычисление слов-маркеров |
| `variants.rs` | Генерация вариантов и эталонов, отработка по Блуму, семантические условия, планирование ловушек для DOCX |
| `office.rs`, `excel.rs` | Извлечение содержимого Excel и PowerPoint, пометка базы Access при загрузке. Контрольные подстановки и пересчёт формул XLSX выполняет `excel.rs` |
| `imgfit.rs`, `meta.rs`, `links.rs` | Подготовка фотографий для модели, метаданные документов Office, чтение ссылок из работ |
| `detect.rs` | детерминированные улики (`Evidence` strong/medium/weak), определение варианта по содержанию, антиплагиат (6-словные шинглы) |
| `core.rs` | `Core`: загрузка файлов, сессия (`%APPDATA%\proverka\session.json`; старая папка `ru.pspu.proverka` переносится `migrate_data_dir`, пути в сессии переписываются в `restore_session`), `finalize()` — правила оценки поверх ответа модели |
| `mcp.rs` | Встроенный MCP-сервер, клиент для проверки внутри процесса, трассировка и серверный транспорт stdio. `McpClient::for_work` запускает предметные проверки до запроса к модели |
| `subject.rs` | Эталоны по заданию и варианту. `run` собирает результаты Excel, Access, SymPy, тестов кода и MCP, `prompt` формирует контекст, `apply` учитывает результаты в оценке |
| `access.rs` | Временная копия `.accdb` или `.mdb`, чтение через системные интерфейсы, проверка схемы, связей и контрольных SELECT |
| `hub.rs` | Клиент внешних MCP-серверов. Настройки запуска, обнаружение инструментов, вызов по stdio, разбор вердикта и ограничение времени дочерних процессов |
| `subject_runtime.rs`, `subject_windows.rs` | Установка и проверка WinPython и пакетов, включая pyodbc. Изоляция тестов и решения в AppContainer |
| `evidence.rs` | Сверка цитат с работой до расчёта баллов и правил оценки |
| `curriculum.rs` | Импорт и сохранение справочника дисциплины, выбор результатов для задания, дополнение данных для журнала |
| `pedagogy.rs` | Профиль пробелов, матрица компетенций и её экспорт. `bloom` подбирает уровень задания на отработку |
| `ctt.rs` | Анализ качества заданий и критериев по группе и дисциплине |
| `validation.rs`, `agreement.rs` | Золотые наборы, паспорт модели, экзамен и A/B-сравнение. Метрики согласия и стабильности оценок |
| `research.rs` | Обезличенный экспорт проверок в JSON и CSV по разрешённым полям |
| `grader.rs` | очередь и потоки, режимы `direct` и `agent`, системные промпты, сбор контекста через MCP |
| `llm.rs` | провайдеры: `ollama` (/api/chat), `lmstudio`/`llamacpp`/`openai` (/chat/completions), `anthropic` (/v1/messages); tool calling; JSON-schema |
| `http.rs`, `llamacpp.rs`, `perf.rs` | Интерфейс HTTP-клиента, управление локальным llama.cpp, показатели скорости модели и видеопамяти |
| `report.rs` | ведомость DOCX (альбомная таблица), XLSX, CSV |
| `journal.rs` | журнал семестра (`journal.json`): реестр групп `{name, program, note}`, списки групп, `assigned` (группа → ФИО → назначенный вариант), записи оценок; `student_for` (фамилия в имени файла → студент с назначенным вариантом → номер в списке, если варианты не розданы) |
| `calc.rs`, `jimport.rs`, `schedule.rs` | Формулы столбцов журнала, импорт из Excel, график занятий и распределение сроков |
| `moodle.rs`, `moodle_ws.rs` | Архивы и обмен файлами с Moodle, прямой доступ через REST |
| `history.rs`, `lessons.rs` | Архив работ и сверка оценок, примеры правок и замечаний преподавателя для следующих проверок |
| `crypto.rs`, `vault.rs` | Криптографические примитивы и ключи, чтение, запись и миграция защищённых данных |
| `extras.rs` | вопросы для устной защиты и отзыв студенту через `grader::ask_once` |
| `localsrv.rs` | LM Studio и Ollama «в один клик»: поиск (`lms`, `LM Studio.exe`, `ollama.exe`, PATH), установка через winget, `server start/stop`, `ollama serve`, `ollama pull` / `lms get` с ходом (событие `local_progress`), `ensure_provider` |
| `anon.rs` | обезличивание для облака (152-ФЗ): `Anon::new(ФИО)`, `apply` (фамилия в любом падеже и латиницей, имя/отчество рядом с фамилией, инициалы, почта, телефоны → «Студент N», `[почта]`, `[телефон]`), `restore` в ответе. Всегда для провайдеров не `is_private()` — через `grader::guard_out`; плюс `mask_people` для незнакомых ФИО |
| `taskphoto.rs` | задания с фото (`SYSTEM_VISION_TASK`, разделитель «=== ОТВЕТЫ ==="), эталон нейросетью (`SYSTEM_SOLVE`), вопросы перед генерацией (`SYSTEM_PLAN`), сохранение в `data_dir/tasks_text` и `add_tasks` с `TaskMeta` |
| `notify.rs` | уведомления Windows: `KINDS`, `wanted(settings, kind)`, `send` → событие `notify`; показывает `main.rs` (`tauri-plugin-notification`) |
| `transfer.rs` | экспорт/импорт всего (`.proverka` = zip + `manifest.json`): части `settings/keys/session/journal/results/looks/files`; внешние файлы → `files/NNNN/<папка>/<имя>`, внутренние → `data/…`; при импорте пути в `session.json` переписываются |
| `updater.rs` | обновления с GitHub Releases (`REPO`, ассет `ProverkaZadaniy.exe`): `check`, `newer`, `due` (`settings.updates.mode`: start/weekly/manual), `download` + скрипт `apply.ps1` (UTF-8 BOM), `apply_and_exit` |
| `docview.rs` | просмотр и правка документов в приложении: модели Word/Excel/PowerPoint/CSV/текста для UI и точечная запись правок (см. «Версия 1.11.0») |
| `api.rs` | все методы для UI (см. `dispatch`): файлы (`add_paths` с `scope`/`group`, `remove`, `clear`, `set_doc_kind`, `set_task_scope`, `set_work_assignment`, `set_work_group`), группы (`group_save`, `group_delete`, `programs_save`), модели (`list_models`, `provider_info`, `lmstudio_reload`, `test_provider`, `detect_local`), проверка (`start_check`, `cancel_check`, `set_override`), ведомость (`report_preview`/`export` с фильтром `group`), `oral`, `feedback`, `export_feedback`, `export_oral`, журнал (`journal*`), MCP (`mcp_info`, `mcp_call`), `prompt_preview`, `open_path` |

### 2.1.5: прямой предпросмотр объектов Access и прозрачность Liquid Glass

* В карточке Access щелчок по имени формы или отчёта открывает его статический макет прямо из базы (современный ACCDB и поздний MDB). Не вызывайте Access, не вычисляйте выражения, не запускайте VBA, макросы, ActiveX или события. Для неподдерживаемых форматов и для точной печатной версии остаются готовые TXT/PDF. Движок оценки Access не меняется.
* Liquid Glass использует прозрачный фон главного окна WebView2 в Windows; степень прозрачности задаётся в оформлении. Другие стили, отключение эффектов и высокий контраст сохраняют непрозрачный интерфейс. Не понижайте контраст оценок и текста: активные таблицы и отзывы остаются читаемыми. Настройка анимаций Windows независима от прозрачности.

### 2.1.4: семестры, просмотр Access и удобство проверки

* В карточке Access есть вкладки «Формы» и «Отчёты». DAO перечисляет имена локальных объектов при наличии ACE; статическая схема формы читается из выгрузки Access, а точный макет формы или отчёта смотрится по приложенному PDF. Не запускайте Access, макросы, VBA или события формы из студенческой базы. Для PDF используйте согласованную пару сборок legacy из pdfjs-dist 6.2.108 (`legacy/build/pdf.min.mjs` и `legacy/build/pdf.worker.min.mjs`): современная сборка требует API новее Chromium 129.
* Для РПД извлекаются компетенции и результаты из обычных абзацев и вложенных списков, а не только из таблиц. Импорт доступен без настройки модели для распознаваемых документов; не ломайте табличные РПД СПО-11 и специалитета. В тестах используются синтетические образцы.
* Индикация проверки показывает число завершённых работ, текущую стадию и модель, не переставляя строки. Из замечания можно перейти к точному месту и выделить его, когда адрес однозначен.
* При прокрутке Excel-предпросмотра журнала закрепляются заголовки и ФИО. График практических работ открывает списки студентов по статусу; автоматически выставленная за несдачу оценка не означает сдачу.
* Семестр принадлежит заданию внутри дисциплины; пользователь выбирает его один раз при загрузке партии. Подбор задания, эталона и запись результатов привязаны к выбранному семестру; не определяйте семестр автоматически по содержимому. Старые записи остаются в «Без семестра». Проверка без задания остаётся доступной.
* Классическое оформление сохранено. Liquid Glass — отдельный стиль интерфейса (панели, меню и окна); таблицы, оценки и отзывы используют непрозрачный фон. При отключении эффектов в системе учитывайте `prefers-reduced-motion`: переходы и прокрутка мгновенные, подсветка места ошибки остаётся статичной.

### 2.1.3: предпросмотр журнала и сигналы проверки

* «Журнал группы» → «Предпросмотр выгрузки» и обе кнопки экспорта используют одинаковые параметры. В `api.rs` методы `journal_preview` и `journal_export` строят одни и те же `JSheet`; `journal_layout.rs` готовит листы Excel и страницы А4 Word. При сохранении из `ui/journal-preview.js` сверяется SHA-256 макета: изменившиеся данные требуют обновления. В браузере не запускаются внешние программы. Переносы при печати зависят от шрифтов в Word.
* Столбец «Сдано, %» считает выставленные оценки из работ и тестов группы, без искусственных двоек, своих столбцов и экзаменов. Средний округляется только для отображения. Итог ставится по исходному среднему и выбранному порогу. Формулы Excel строит только ядро; при текстовых отметках и особых правилах долгов сохраняются рассчитанные значения. Компетенции берутся из сохранённых баллов журнала через `pedagogy::from_journal`, не восстанавливаются по оценке.
* В «Настройки → Звук» интерфейсные пакеты отделены от пяти схем проверки. `ui/sound-studio.js` воспроизводит полифонические сигналы с ADSR и фильтром, пользовательские файлы и проверенные пресеты. События: `checked`, `batch`, `warning` (вместо обычного сигнала при признаках нарушений), `error`. Настройки: `sound_scheme`, `sound_bindings`, `sound_library`, общая громкость `sound_volume`. Учитывать глобальное отключение и выключатели групп событий.
* `sounds.rs` разрешает `sound_store` и `sound_read` только для фиксированных имён <событие>.<mp3|wav|ogg> в подпапке sounds данных приложения. Лимит 2 МБ, интерфейс проверяет декодирование, моно/стерео и длительность до 10 секунд. `sound_generate` использует активную модель шага 3 без инструментов и без данных работ. Строгий JSON: 3–5 пресетов, в каждом 1–12 нот; проверяются типы, диапазоны и точный состав полей. Генерация ничего не назначает автоматически.

### 2.1.2: «Без задания (свободная проверка)»
* Шаг 2, добавление файлов и групповое назначение: флаг `free_check: true` отличает явный выбор от автоматического подбора. При отсутствии наборов новые файлы в интерфейсе по умолчанию идут на свободную проверку. В `Work.free_note` и сеансе пустая строка означает свободную проверку без пожелания, отсутствие поля — обычный режим. Пожелание учитывается в кэше и при повторном использовании результатов.
* Для свободной проверки не подбирать набор по группе или содержимому, не требовать вариант, не использовать ключи, маркеры и ловушки. Сохранять проверки ИИ и заимствований, факты Excel и чтение Access. Отдельная инструкция действует в прямом и агентном режимах и при втором мнении. Ведомость и журнал: «Свободная проверка», фильтр `__free`.

### Предметные проверки в 2.1.0

* **Access.** При загрузке `docx::extract` вызывает `office::access_document`. Это краткая пометка о формате. При просмотре `docview::kind_of` возвращает `access`, а обработчик `doc_view` в `api.rs` вызывает `access::read`. Тот же метод использует `subject.rs` при проверке. В UI ищите `accessViewer` с вкладками таблиц, связей и SQL.
* **Чтение базы.** Нужен Microsoft Access Database Engine x64. `tools/subject/access.ps1` через DAO читает метаданные, список локальных таблиц и тексты сохранённых запросов. Строки читает `runner.py` через pyodbc, резервный путь — `System.Data.OleDb` в том же PowerShell-скрипте. Связи берутся из `MSysRelationships` или DAO. Работайте с копией только для чтения. Пропускайте системные и связанные таблицы. Не запускайте Access, VBA, AutoExec или сохранённые запросы студента.
* **Эталон Access.** Для просмотра берутся первые 100 строк каждой таблицы. Для контроля допускается до 16 одиночных SELECT преподавателя по локальным таблицам, до 1000 строк результата на запрос. Сверяйте число, строку или таблицу в порядке выдачи. В контекст модели передаются схема, SQL студента и итоги проверок без строк предпросмотра.
* **Внешний MCP.** В `editLocalServers` и API `mcp_local` / `mcp_local_save` задаются `name`, `active`, `command`, `args`, `env`. В `local-mcp.json` хранятся параметры доверенных локальных программ. Не переносите их с заданием и не пишите значения `env` в логи. API `mcp_probe` проверяет соединение для черновика без сохранения, `mcp_tools` запрашивает список инструментов сохранённого сервера. Для команды `.py` используется Python предметной среды. Строку аргументов разбирайте в `parseMcpArgs`, запускайте процесс без shell. В задании сохраняются сервер, инструмент и JSON-эталон. `hub::call` передаёт `work` и `reference` по JSON-RPC, ожидает `status` и диагностику. Лимит обмена — 15 секунд.

### Дисциплина, анализ и работа с вариантами в 2.1.0

* **Импорт РПД.** В `readSyllabus` PDF.js читает текстовый слой PDF. Для DOCX, RTF и TXT служит API `learning_text`. В `learning_parse` модуль `curriculum.rs` выделяет раздел 1 через `docx::learning_section` и отправляет его фрагменты в `llm::curriculum_fragment` со строгой JSON-схемой. Раздел 3.1 с тематическим планом в запрос не включайте. Используйте активную модель шага 3. В `curriculum::parse` проверяйте идентификатор провайдера и имя модели из UI. Для внешних провайдеров и моделей с `cloud` в названии обезличивайте отправляемые фрагменты через `grader::anon_for`. Оригинал раздела оставляйте для сверки в интерфейсе. В `openLearning` преподаватель правит предпросмотр до вызова `learning_save`.
* **Матрица.** `curriculum::learning` дополняет `pedagogy::snapshot`. Для выбранного кода приоритет имеют баллы привязанного критерия. Если их нет, используется доля баллов всей работы, а без баллов — `(итоговая оценка − 2) / 3`. Это косвенная оценка результата, она не добавляет баллов.
* **CTT.** Вкладка `mountCtt` вызывает API `ctt` → `ctt::analyze`. Анализируйте завершённые работы с полной балльной рубрикой раздельно по заданию и шкале. Индекс лёгкости `p` — средняя доля баллов от максимума. Для критерия ранжируйте работы по сумме остальных критериев. `D` — разница средних долей верхних и нижних 27 % с учётом равенства баллов на границе, `r` — корреляция Пирсона с суммой остальных критериев. Для анализа задания в целом берите последние результаты студентов, выполнивших весь комплект. Сравнивайте балл за задание с суммой по остальным заданиям. Пороги подсветки — `p < 0.05`, `p > 0.95`, `r < 0.1`. При нехватке данных показывайте прочерк.
* **Блум.** При отработке пробелов `variants::generate` передаёт в `pedagogy::bloom` уровень и описание затруднений. Уровни 1–4 соответствуют знанию, пониманию, применению и анализу. В режиме `auto` ориентиром служит тип прошлой ошибки. Уровень применяется и к заданию, и к эталону.
* **Ловушки.** В генераторе вариантов см. `auto_traps` и `semantic`. В редакторе `trapDialog` вызывает `trap_plan` → `variants::plan_trap`. Для нового DOCX план передаётся в `save_task_text`. Для существующего `trap_apply` сверяет хеш, сохраняет резервную копию и обновляет документ. `docx::insert_traps` вставляет белый текст 1 пт и видимое микроусловие в выбранный вариант. После разбора `assign.rs` связывает маркер с вариантом. Отмена через `doc_restore`.
* **Удаление набора.** Вызов `remove` с `kind: "set"` и полным `id` набора использует общий снимок для отмены. `Core::remove_set` удаляет документы набора и его записи в `subject_checks`, `rubrics`, `set_subjects`, `learning_links`. Сохраняйте общий справочник, работы студентов и одноимённые ПР для других групп.
* **Удаление работ.** На шаге 2 и в ведомости `removeByFilter` запрашивает `filter_works` → `Core::filter_ids`. Группа, задание, статус (`unchecked`, `read`, `late`) и выделенные строки применяются вместе. После подтверждения количества передавайте в `remove` исходный фильтр и список ID. Ядро повторно сверяет выборку, удаляет работы и результаты из сессии, пересчитывает совпадения. Для отмены сохраняется один снимок. Исходные файлы преподавателя и журнал остаются на месте.

### Excel, PowerPoint, фото и сканы
* `office.rs`: `from_xlsx` (sharedStrings, листы по workbook.xml + rels, «Строка N — A: … | D: =B2*C2 → 150», скрытые листы, диаграммы `xl/charts`, фильтры/УФ/закрепление) и `from_pptx` (порядок слайдов по presentation.xml, текст/таблицы, заметки, рисунки, переходы, анимации, гиперссылки, скрытые слайды). Без `###`/`**` — иначе `detect.rs` примет это за Markdown из чата; ссылки на ячейки в формулах `text::find_variant` не считает вариантом.
* Изображения: `docx::IMAGE_EXT`, `Extracted.needs_images`. `Work.pages: Vec<Page{src,file,hash,size,ready}>`, `Work.sources` (присоединённые файлы, сохраняются в сессии), `transcript`/`transcribed`. `core::group_pages` при добавлении папки объединяет фото одной работы; `Core::attach_sources`, API `merge_works {ids}`. Word без текста с фото → `media_pages`.
* Подготовка в UI (`prepareFiles` в app.js, вызывается при старте, после добавления, после Moodle и перед `start_check`): PDF → `set_pdf_text` (или `failed`), скан (мало текста) → страницы в JPEG → `set_pages`; большие фото (`prep`) → уменьшение до 2000 px → `set_page_image`. Файлы — в `<data>/pages`.
* Распознавание: `grader::transcribe` перед проверкой, `Msg::UserImages` (OpenAI `image_url` data URL, Ollama `images`, Anthropic `image`), кэш `<data>/pages/<hash>.txt`, `core::apply_transcript`. Нет vision → `vision_error`. llama.cpp: `llamacpp::find_mmproj` добавляет `--mmproj`.
* `tools/mock_llm.py`: отвечает на изображения; `MOCK_MODE=novision` — ошибка «Model does not support images».

### Ссылки в работах (`links.rs`)
`find_in_file` (гиперссылки из `*.rels` OOXML, `text:a` ODT, `<a href>` HTML) → `Work.urls`; `Work::all_urls` добавляет адреса из текста (`find_in_text`). `settings.links {enabled, max}`. `grader::fetch_links` перед проверкой → `Work.link_docs` (не сохраняются) и `Outcome.links` (сводка). MCP `get_work_links` (в `AGENT_TOOLS`), в прямом режиме — раздел «МАТЕРИАЛЫ ПО ССЫЛКАМ» (доля бюджета 0.2, `detect::neutralize`). `submit` добавляет в `review` неоткрытые ссылки и инъекции. Скачивание — `HttpClient::get_raw` (без авто-redirect; в `main.rs` на ureq), каждый шаг переадресации проверяет `links::allowed` (запрет локальной сети; для тестов `PROVERKA_ALLOW_LOCAL_LINKS=1`). Особые случаи: Google Docs/Sheets/Slides → export, Google Drive → uc?export=download (+confirm), Яндекс Диск → cloud-api public download, GitHub → API (repo, tree, readme) / raw. `open_url` открывает ссылку через rundll32 (не cmd).

### Ссылки: защита от роботов
`links::get` — куки между переадресациями (`Jar`), пауза 1,2 с на сайт (`polite`), повтор после 429, обнаружение круга. Если сайт не пустил (401/403/429, круг, `looks_blocked`) — `HttpClient::render_page`: в `main.rs` окно WebView2 за экраном (`CAPTURE_JS` отдаёт `innerText` переходом на `https://proverka-capture.invalid/?d=…`, `on_navigation` его перехватывает и не пускает в локальную сеть). `fetch_cached` — кэш ссылок на сеанс. `focus_text` срезает меню перед заголовком.

### Объекты Office (`office.rs`)
`chart_text` (тип, заголовок, оси, ряды из кэша или ссылка на ячейки; chartEx), `smartart_text` (дерево по `cxn parOf`), `drawing_texts`/`comments_text` для Excel, `part_rels`. Word: `parse_document_xml_with(…, embed)` вставляет диаграммы и SmartArt на место, пропускает `mc:Fallback`, читает OMML (`m:t`, дроби, степени, корни) и `v:textpath`. PowerPoint: `slide_text` возвращает `Embeds` (C/D/V). Картинки внутри документов — `Core::media_pages` (word/ppt/xl/media, Pictures) → `Work.pages`; `Work::embedded_pictures`; в `grader::transcribe` они необязательные (`settings.media {images, max_images}`), ошибка модели не останавливает проверку; `compute_plagiarism` их описания не сравнивает.

### Обязательные файлы
`detect::required_files(task)` — виды файлов из фраз про сдачу (группы «или»), `file_kind`/`kind_label`. `Core::scan` заполняет `Scan.required_files/submitted_files/missing_files` (файлы работы, `Work.extra_kinds` — вложенные объекты `embedded_kinds` и нечитаемые файлы из папки Moodle, ссылки Google). Правило `rules.missing_files {enabled, max}` в `finalize`; в промпте — состав работы и предупреждение. `text::clip_parts` делит бюджет между файлами («=== Файл «…» ===»). `group_pages` объединяет документы с одинаковым именем. `refinalize_all` — при запуске и при смене `rules`/`penalties`/`caps`.

### Очередь проверки
Очередь общая — `Core.queue` (её читают потоки `grader::run`), `Core.run_total` — сколько работ в проверке, `Core.dropped` — снятые во время проверки. API `enqueue {ids}` и `dequeue {ids}` работают во время проверки. `grader::should_stop` (общая отмена или снята текущая работа потока — `CURRENT` thread_local) проверяется вместо `core.cancel` внутри проверки работы. Excel-ведомость: порядок частей листа по схеме OOXML (`autoFilter` до `mergeCells`).

### Проверка Excel, токены, время
`office::xlsx_facts` → `Work.xlsx` (формулы, числа без формул в «формульных» столбцах, итоговые строки, виды диаграмм); `detect::task_needs_formulas`, `detect::task_chart`; `Core::excel_checks` → `Scan.excel_findings/excel_ok`; правило `rules.excel_checks {enabled, max}`. Токены: `store_tokens` шлёт событие `tokens` (по работе и за проверку, `Core.run_tokens_*`), итог — в `run_state`. `Outcome.checked_at` ставится по окончании проверки работы; `report::fmt_dt` (часовой пояс `TZ_MIN` присылает интерфейс в `tz`) — «Проверено: …» в ведомости. Во время проверки `set_settings` разрешён для `theme`, `sound`, `sound_volume`, `animations`, `tray`.

### Вариант работы
`detect::scan_work`: `variant_in_name` (`find_variant_in_name`), `variant_in_text` (первые 40 строк — любые формы, дальше — только словом). При расхождении главнее имя файла (`Scan.variant_notes`). `Scan.variant_source`: `name`/`text`/`single`/`roster`/`content`/"". `Core::scan` подставляет вариант из списка группы (`Core::roster_variant`), если номера нет нигде, и пишет расхождение со списком. При `content` условие подбирается по похожести (`best_match_variant`) только для проверки — наружу (`variant_shown()`: ведомость, журнал, `work_json.variant`) такой номер не идёт; `work_json.variant_checked` — по какому варианту проверялось. `variant_missing_cap` — только если номера нет ни в имени, ни в тексте. `variant_notes` попадают в `reasons`.

### Списки групп и раздача вариантов
API: `roster_import {path | image(base64)+mime}` (Excel/Word/текст через `docx::extract`, фото — `grader::vision_text` с `SYSTEM_VISION_ROSTER`), `roster_parse {text}`, `journal_roster {group, names, variants:{ФИО: вариант}, variant_is_number}` (после сохранения — `refinalize_all`). `journal_view` отдаёт `groups[].variants`. Раздача (по порядку, по кругу, случайно поровну) — в UI (`editRoster`).

### Работа в парах
`Journal.teams` (группа → ФИО → номер пары), `team_of`. `Core::authors(ws, w)` = `main_student` (бывший `student_of`) + фамилии одногруппников из имени файла и титульных строк (`roster::mentioned`: уникальные слова ФИО от 4 букв, кириллица и `roster::translit`) + напарники по `teams`. `student_of` возвращает их через « и ». Журнал (`journal_add_current`) и `moodle_grades` пишут оценку каждому автору. `compute_plagiarism` выкидывает пары работ с общими авторами (если хоть у одной авторов больше одного) в `Workspace.team_dups` → `work_json.team_twin`. `student_for`: вариант, назначенный одной паре, тоже определяет студента. API `journal_student {group, student, action: delete|rename, to}` (`Journal::delete_student`, `rename_student` — объединение оценок).

### Работы на фото
`add_photo_work {paths, group, student}` — первая картинка = работа, остальные `attach_sources`. `SYSTEM_VISION` просит восстанавливать неразборчивый почерк по смыслу с пометкой `[?слово]`; `grader::transcribe` добавляет к запросу условие варианта (из имени файла или единственного) как подсказку. Системные промпты проверки знают про `[?…]` и не снижают оценку за почерк.

### Оформление
`settings.look_style` (id из `STYLES`: notebook, glass, fluent, swiss, soft, brutal, news, terminal, neon) → `data-style` на `<html>`; правила стилей в конце styles.css, все вида `[data-style="x"] .класс` — поэтому они же работают в живых превью (`.pv[data-style]` в `stylePreview`). У brutal/news/terminal/neon свои цвета (`[data-style="x"][data-style]` — специфичность выше схемы; CSS схем вставляется в начало `<head>`), `palette:false`, тёмность берётся из стиля. `settings.theme` (id из `THEMES` в app.js или `auto`), `font_ui`, `font_head`, `font_size`. Тема задаётся 5 опорными цветами, остальные переменные выводит `themeVars()`; CSS тем генерирует `installThemeCss()` (кроме `paper` и `uv`, они в styles.css). Тёмные темы ставят `data-dark` — все тёмные поправки в CSS через `[data-dark]`. Шрифты — переменные `--font-ui`, `--font-head`, `--font-mono`, `--fs`; системные шрифты проверяются `fontAvailable()` (сравнение ширины текста). Окно — `openLook()`. Эти ключи разрешено менять во время проверки.

### Сборка, версия
`tools/build.ps1` (-Notify из `Собрать.bat`): номер сборки в `tools/build_number.txt` (растёт после успешной сборки), `src-tauri/build_info.txt` = «v1.N.0 · сборка N · ревизия · дата», `build.rs` передаёт его в `PROVERKA_BUILD` → `app_info.build`. В конце — окно «Сборка готова» / ошибка, перед копированием — закрытие запущенного приложения. Обрыв JSON-ответа: `grader::budget_boost` удваивает лимит ответа до 3 раз.

### Несколько моделей-проверяющих
`settings.double_check.checkers = [{provider, model, num_ctx, no_think?}]` (старый формат `provider`+`model` читается `grader::checkers_of`). `grader::checker_providers` собирает провайдеров (id `<provider>#<n>`), контекст каждого определяется перед проверкой и сохраняется (`remember_checker_ctx`). Мнения копятся в `llm.opinions` (первое дублируется в `llm.second_opinion`), объединение — `Core::attach_second_opinion` (политики primary/avg/median/min/max → `llm.merged_grade` → `refinalize`).

### Moodle (`moodle.rs`)
`parse_name` разбирает «ФИО_id_assignsubmission_…», `unzip` (с защитой от «..», время файлов из архива), `collect` выбирает главный файл студента, остальные (`extra`) `moodle_import` присоединяет через `attach_sources`; повторный импорт того же ответа пропускается (ФИО + хэш + имя). Присоединённые PDF ждут интерфейс: `Work.pending_pdf` → `pdf_sources` в JSON → `read_file_b64 {source}` → `set_source_text {i, text, images|failed}`; ФИО хранится в `Work.student` (сохраняется в сессии; `add_works` сам распознаёт имена Moodle). API: `moodle_import {path, group, roster}`, `moodle_grades {path, group, feedback}` — заполняет CSV-таблицу оценок Moodle (`parse_csv`/`write_csv`, сопоставление ФИО `same_person`).

### llama.cpp в один клик (`llamacpp.rs`)
`find_bin` (settings.llama.bin_dir → папка данных → PATH), `install` (GitHub releases/latest: CPU-сборка + CUDA/Vulkan + cudart, `HttpClient::download`, распаковка через `tar` Windows), `scan_models` (gguf без mmproj и без хвостовых частей шардов), `start` (по llama-server на модель, порты с 8090, ожидание `/health`, журналы в `<data>/llama.cpp/logs`), `register` (провайдеры `llamacpp-auto-N`, первая — активная, остальные — `checkers`), `stop_all` (вызывается и при выходе из приложения в `main.rs`). События интерфейсу — `llama`.

### Группы и «для кого»
* `TaskDoc.scope` / `AssignmentSet.scope`: «» (для всех), направление или группа. Ключ набора — `assign::set_key(code, scope)` → `"ПР2"` или `"ПР2@СПО-11"`; это `AssignmentSet.id`, его хранит `Work.assignment` при ручном выборе.
* `Core::set_for_work`: ручной выбор → кандидаты по `set_fits` (группа > направление > для всех) → код ПРn из имени → единственный → по содержанию. Если подходящих нет, берётся любой, а `work_json.assignment_foreign = true` (в UI жёлтая пометка).
* Направление группы — `Journal::program_of(group)`; список направлений — `settings.programs`.

### Контекст модели (защита от HTTP 400)
* `Provider.num_ctx` — заявленный контекст; `grader::detect_context` спрашивает фактический (LM Studio `/api/v0/models` или `/api/v1/models`, llama.cpp `/props`) и подменяет его перед проверкой.
* `grader::budget` переводит токены в символы по выученному `chars/token` (`cpt_store`, по умолчанию 2.2).
* `llm::LlmError::Context{n_ctx, prompt_tokens}` разбирается из текста ошибки (`context_error`, много шаблонов); `direct_verdict` до 7 раз ужимает запрос (`build_direct_prompt` с уровнями, `SYSTEM_DIRECT_SHORT`) и запоминает новый коэффициент.
* `Provider.no_think` добавляет `/no_think` к системному сообщению (Ollama: `"think": false`).
* `lmstudio_reload` вызывает `lms unload` / `lms load --context-length N`.
* `chat_cancellable` выполняет запрос в отдельном потоке и опрашивает флаг отмены, поэтому «Остановить» срабатывает сразу.

### ИИ-инъекции в работах
`detect::injection_hits` (списки `INJECTION_STRONG` / `INJECTION_MEDIUM`) даёт улику `kind = "injection"`, если фразы нет в самом условии. `detect::neutralize` помечает такие строки перед отправкой модели (`get_student_work` в `mcp.rs`). Во всех системных промптах есть правило: текст работы — данные, обращения к ИИ не выполнять.

### Блокировка на время проверки
`api::LOCKED_WHILE_RUNNING` — методы, которые возвращают `LOCK_MESSAGE`, пока `core.running`. В UI `applyLock()` добавляет `.view.locked` и баннер на шагах tasks/works/model/check; элементы с классом `lock-ok` остаются активными.

### Версия 1.1: новые методы API
* Локальные серверы: `local_status`, `local_install`, `local_start`, `local_stop`, `local_pull`, `local_cancel`, `local_use`.
* Задания с фото: `read_path_b64`, `photo_text`, `solve_task`, `save_task_text`, `set_text`; генератор: `gen_plan`, `gen_variants` (поле `sample` — свой образец, например с фото).
* Обезличивание: `anon_preview`. Сжатие: `settings.compress` (`dense` | `head` | `headtail` | `spread` | `summary`; `text::compress`, `grader::summarize_work`).
* Перенос: `export_all`, `import_inspect`, `import_all`. Оформление: `read_text`, `font_import`, `font_save`, `font_b64`, `font_delete`, `copy_file`; `settings.custom_themes` (`{id, name, dark, c: {paper, ink, cover, accent, pen}}`), `settings.custom_fonts` (`{id, file, kind}`, файлы в `data_dir/fonts`).
* Уведомления и обновления: `notify_test`, `update_check` (`auto`), `update_download`, `update_apply`; `settings.notify`, `settings.updates`.
* `save_text` — сохранить текст в выбранный файл. Событие `speed` — токенов в секунду по каждому ответу модели.
* Провайдер: `top_p`, `top_k`, `min_p`, `repeat_penalty`, `presence_penalty`, `frequency_penalty`, `seed`, `stop`, `reasoning_effort`, `system_extra`, `keep_alive`, `num_gpu`, `num_thread`, `retries`; у проверяющей модели — `checker.opts` поверх провайдера.
* Во время проверки разрешено менять только «безопасные» ключи настроек (см. `handle()` в `api.rs`).

### Версия 1.20.0 — отработки, фигуры Word, окно первого запуска
* `journal::Lesson`: `makeup`, `for_date` (JSON `for`), `no_credit`; `Lesson::from_json/to_json`. Выбор студента хранится в самой отметке: `«+>2026-11-09»` или `«+>none»` (`split_mark`); `mark()` отдаёт без хвоста; `set_makeup_target`; `set_lesson`/`delete_lesson` переносят и снимают ссылки на дату. API `journal_makeup {group, student, date, for}`; `journal_lesson` принимает `makeup`, `for`, `no_credit`.
* `journal_view`: отработки не входят в `held` и пропуски; пришедший (`+`/`+-`) закрывает пропуск: выбор студента → `for` занятия → самый ранний незакрытый до даты отработки (при `no_credit` или `none` — не закрывает). У студента `att_closed {пропуск: отработка}`, `att_open`, `att_nocredit`; у занятия `makeup`, `for`, `no_credit`. Выгрузка посещаемости: «н (отр. дд.мм)», заливка E2F0D9. UI: `attCell`, `redrawRow`, `pickFor`, класс `.mk`, `.a-done`; в статистике `att.madeUp`, отработки исключены из `held`.
* `docview`: `docx_shapes` — `wps:wsp`, группы `wpg:wgp`/`grpSp` (пересчёт chOff/chExt через `ShMap`), полотно `wpc`, `pic`/`cxnSp` в группах; `mc:AlternateContent` → `Choice` (раньше весь блок пропускался). Цвета: `theme_colors` (theme1.xml) + `dml_color` (schemeClr, lumMod/lumOff/shade/tint), стиль фигуры `wps:style` (fillRef/lnRef/fontRef). Якорь → `float {x, y, hr, vr, ha, va, wrap, behind}`. UI: `dvGeom` (preset geometry → SVG), `dvShapesHtml` (только `span` — внутри `<p>` нельзя `div`), `dvPlaceFloats(page)` — абсолютно в `.dv-page`/`.wt-doc` от абзаца; следующий абзац с текстом сдвигается ниже фигуры. SmartArt тоже на `span`.
* `openFirstRun`: живой предпросмотр `applyTheme(look.theme, look.style)` + `applyFonts`; выбор `PERF_PRESETS` → `perfPatch`; закрытие без «Готово» возвращает оформление (MutationObserver).

### Версия 1.19.0 — установщик, данные, импорт, Moodle, PDF, просмотр документов
* `tools/setup.nsi` переписан: страницы «для меня / для всех» (`/ALLUSERS`, для всех — права администратора, перезапуск через `runas`), папка установки (`DirLeave` — проверка записи), папка данных (`/DATA=` → `data_location.txt` рядом с exe, UTF-16LE с BOM), `.onInstFailed`/`Abort` — «Установка не завершена». `allusers.flag`, реестр HKLM или HKCU. Удаление: секции `UnSecBackup` (`exe --backup-data <путь>` → `transfer::backup_all`) и `UnSecData` (`exe --wipe-data` → `core::wipe_user_data`, затем папки во всех профилях). CI (`release.yml`) проверяет оба режима.
* `core`: `installer_data_dir()`, `read_pointer` (UTF-8/UTF-16), `DATA_ENTRIES`, `wipe_user_data()` (в чужой папке удаляются только известные файлы), `settings.onboarded` (у существующих установок — true), `work_json.file_times`, `Topic.no_debt` (без долга и без «2»: `no_two`, `is_due`), `journal::clear_attendance`, API `journal_attendance_clear`, `app_restart`; `open_in_os` (Windows) — `explorer /select,` с обратными слэшами без `\\?\`.
* `transfer`: `JOURNAL_BY_GROUP` (в том числе `lessons`, `attendance`, `aliases`; раньше посещаемость не переносилась), `semester_periods`; `Parts.merge_session/merge_journal/wipe` из `modes`/`wipe`; `backup_all`. UI `importPartsModal`.
* `updater::apply_and_exit`: нет записи в папку программы → PowerShell `-Verb RunAs`; версия в HKCU и HKLM.
* `docview`: `chart_model` (тип, ряды, `ref` на ячейки, если в файле нет кэша значений — UI `dvChartFill` берёт их с листа), `smartart_model` (уровни `d`), `xlsx_drawings` (якоря from/to в px, img/chart/text), `shift_formula` для общих формул (`raw` у зависимых клеток). UI: `dvChartSvg`, `dvSmartHtml`, `placeDrawings` (слой `.dv-draw` поверх `.dv-grid`, `th[data-xr]`).
* `moodle`: `unzip_bytes` — вложенные .zip (до 2 уровней), одноимённые файлы «(2)», `short_name` (≤120 знаков, часть с ФИО сохраняется); `collect_ex` → студенты без проверяемых файлов (`moodle.no_files`). `zip`: ZIP64 (`zip64_fix`, EOCD64), `inflate` не резервирует больше 64 МБ по подсказке. `add_works_ex`: фильтр «ведомость/ответы» не применяется к путям с `_assignsubmission_`. `moodle_import`: нечитаемый главный файл → следующий файл студента.
* PDF: UI `pdfFigures(pdfjs, doc, limit)` (операторы `paintImageXObject`/`paintInlineImageXObject`, объекты `page.objs`/`commonObjs`, мелкие пропускаются, иначе — страница целиком) → API `set_pdf_images {id, images, total}` → `Core::set_pdf_figures` (страницы `…-pdfimg-N.jpg`, `is_pdf_figure`, `w.images`); `embedded_pictures()` и `inside_doc` в `grader` считают их рисунками документа. Текст читается постранично с `try`.
* UI: `openFirstRun()` (при `onboarded === false` в Tauri или `?firstrun`), `vaultEnabledModal`, `clearAttendance`, `fileTimeNote`, `gradeSvg(…, "lg")`, `.grade {flex: none}`, поле перетаскивания — `flex-wrap`.

### Версия 1.18.1
* `statsHtml`: оглавление `nav.toc` переносится (`flex-wrap`), на узком экране — прокрутка с затуханием; подписи — `TOC_SHORT`; `scroll-margin-top` секций — по высоте оглавления; активный пункт прокручивается в видимую часть.

### Версия 1.18.0 — разбор комментариев, короткие имена тем
* `journal_opts.comment_ignore` (тексты комментариев; сравнение по `rule_norm`): в `journal_view` для такой записи пометки из текста (`ai_text`, `copy_text`, `no_variant`) снимаются и свои правила не применяются; клетка `comment_ignored`. `journal_opts.comment_seen` — просмотренные (только для UI).
* `journal::denies` — отзыв отрицает нарушение («не обнаружено», «признаков … нет», «без нейросетей», «совпадений нет»), если нет явного «да» (`strong`); используется в `mentions_ai`/`mentions_copy`. Тест `comment_tests`.
* API `comments_classify {comments[]}` → `{items: [{comment, as, phrase, why}]}` — `grader::ask_once` с `SYSTEM_COMMENTS` (до 80 комментариев).
* `journal::auto_short`: нумерация «1.3. Задание 2» → «1.3.2», «Практическая работа №1» → «ПР1», ЛР/КР/СР, тест без номера → «Тест: два слова из кавычек»; в `journal_view` автоимя, совпавшее с шифром другой темы группы, не используется.
* UI: `CM_HINTS` (регулярки → as/почему), `cmHint`, `cmCollect(j)` (комментарии с `status` ignored|rule|auto|none, `pending`), `cmPendingCount`, `openCommentReview()` (`#jComments`, вкладки, `comments_classify`, сохранение в `text_rules`/`comment_ignore`/`comment_seen`). Статистика: `tLabel(t, n)`, `tLabelsUnique(topics)` (`t._label`), чипы `.sd-cl` с многоточием.

### Версия 1.17.0 — подробная статистика, оформление HTML-отчёта
* `stats_export` (xlsx): `fills` читаются с пустыми клетками (`Json::str_list` пустые выбрасывает — заливка съезжала влево). Не использовать `str_list` для позиционных списков.
* UI: `debtWhy(s, t)` (долг с причиной: `viol_debt`, `rule_debt`, нет оценки при `due`), `statsDetails({topics, stud, per})` → `model.det {students, topics, lessons}`, `statsDetailHtml(det, "students"|"topics"|"lessons", multi)` — общая разметка `sd-*` для окна и HTML; в `build()` у студента `debtList`, `rank`/`rankOf`, `per.due` и `missing` — через `debtWhy`. Разделы `students_d`, `topics_d`, `lessons_d` в `JS_SECTIONS` (localStorage `jsSecsV = 2` — включить у тех, кто уже выбирал разделы); таблицы `detStud`/`detTopics`/`detLessons` в `tables()` → листы Excel и Word.
* Подписи SVG: `svgTextW` (примерная ширина), `svgLabelPane(labels, w, size, share)` → `{pl, fit}`; `svgHBars` считает правое поле под значение и `note`.
* HTML-отчёт: `statsHtml(…, look)`; `SH_THEMES/SH_LOOKS/SH_FONTS/SH_HEADS/SH_SIZES`, `shLook()` (localStorage `jsHtmlLook`); атрибуты `data-theme|look|font|head|size` на `<html>`, темы — переменные CSS (`light()`/`dark()`), `auto` — по `prefers-color-scheme`; панель `#lookBtn`/`#lookPanel` (выбор зрителя — localStorage `proverka-stats-look:<путь>`), поиск/фильтры `#sdFind`, `#sdRisk`, `#sdDebt`. Окно перед сохранением — превью в `iframe srcdoc` (`sandbox="allow-scripts"`).

### Версия 1.16.0 — правила подсчёта журнала
* `settings.journal_opts.att_excused`: `missed` (по умолчанию) | `skip` | `present`; `api::excused_mode`. В `journal_view`: у студента `att_held` (занятий, которые ему считаются: при `skip` — без «у»), `att_missed`/`att_pct` и имена формул `пропущено`/`занятий`/`посещаемость` — от `att_held`; новое имя `уважительных`; при `present` «у» входит в `att_present` и `lessons[].present`. У группы `att_excused_mode` (подпись в `attendance_sheets` и в легенде UI). `semester_summary` берёт `att_held` студента.
* `journal_opts.viol_debt`: `off` | `all` | `ai` | `plagiarism` (`mixed` — долг при любом не `off`), `viol_debt_grade`: `keep` | `drop`. Клетка с оценкой и действующим нарушением → `viol_debt: true`, `missing += 1`; при `drop` оценка не идёт в средние, свои средние и формулы (`tv` — None). `journal_debtors` пишет такие темы в «Не сдано» с пометкой ИИ/списано.
* `journal_opts.text_rules [{text, as: debt|debt_drop|ai|plagiarism|mixed}]`, `api::rule_norm` (строчные, ё → е, пробелы): совпадение в `Entry.comment` → ai/plagiarism/mixed становится действующим нарушением (если своего нет, дальше — как обычное нарушение, в том числе `viol_debt`), debt/debt_drop → долг (`debt_drop` — без оценки в средних). В клетке `rule_debt`, `rules` (сработавшие тексты); без оценки и не просроченная тема — тоже долг. `journal_debtors` пишет «тема («правило»)».
* UI: `#jRules` → `openJournalRules()` (ключи выше + `tests_min2`, таблица правил `data-trt`/`data-tra`/`data-trd`), `vdLegend()`, `sup.vdebt` в клетке.

### Версия 1.15.0 — другие ФИО, незнакомые студенты, свои слова
* `journal::Journal.aliases` (группа → ФИО → другие ФИО через «; »), `aliases_of`, `set_aliases`, `find_student(group, name)` (список → `same_person` → другие ФИО), `split_aliases`, `pub norm_person`. `rename_student` добавляет старое ФИО в другие, `delete_student`/переименование группы их учитывают; `student_for` шаг 1а — фамилии из других ФИО. В `core.rs` поиск по списку — через `find_student`.
* API `journal_student {action: "aliases", aliases: []}` (ФИО другого студента группы — ошибка); `journal_view` отдаёт `groups[].aliases`. UI: поле `#esAl` в карточке студента.
* `jimport::Opts.who` (ФИО из книги → `skip` | `add` | ФИО из списка; при `apply` выбранное запоминается как другое ФИО), `att_words`/`grade_words` (`word_key` → значение), `suggest` (то же имя+отчество или фамилия+имя). Ответ: `unknown_info [{name, group, suggest, choice}]`, `att_words`/`grade_words [{word, sample, n, value}]` (слова собираются и в пропущенных строках). API `journal_import_xlsx {who, att_words, grade_words}` + `settings.journal_opts.att_words/grade_words`. UI: таблицы `data-who`, `data-aw`, `data-gw` в окне импорта, слова сохраняются через `set_settings`.
* `journal_export {att_labels}` (или `settings.journal_opts.att_labels`): подписи «+», «+-», «н», «у» в `attendance_sheets` и легенде. UI `#jeAttL` (`data-al`).

### Версия 1.14.0 — семестры
* `journal::SemPeriod {name, start, end, groups}`, `Journal.sem_periods` (`semester_periods` в journal.json, переименование группы учитывается), `Journal::semester_for(group, ymd)` (календарь группы → общий → `semester_of_date`), `semester_order` (сортировка семестров). `journal_view`: семестр темы — `t.semester` или по `issued`, иначе по `deadline`; занятия — по календарю; `semesters` включает календарь, в ответе `semester_periods`. `schedule.rs` — тоже через `semester_for`. API `journal_semester_periods {periods}` (проверка дат и пересечений в одних группах; с отменой).
* `journal_export {sem_mode: filter|each|joined|summary, semesters, summary, final_round: 0.5|0.6|0.7|none, final_na, year_mode: grades|finals}`; `semester_summary` (→ лист + `SemStat` по студентам), `joined_sheet` (листы `journal_sheet` по семестрам склеиваются по (группа, студент), заголовки «1 сем. 2026/27: …», в конце итог за всё), `final_grade`, `final_thr`, `grade_fill`, `semester_short`. Столбец `cols.final` — «Итог по среднему».
* UI: `openSemesterCalendar` (#jfSemCal, ссылка в выгрузке), блок «Семестры и итоги» в `exportJournal` (настройки — в `jexpCols.__sem/__sum/__round/__year/__na`).

### Версия 1.13.0 — шифрование по желанию
* `vault::init` без `vault.json` больше не создаёт ключ: шифрование выключено (`set_slot(None, false)`, файлы пишутся как есть); при переезде из зашифрованной папки ключ переносится. `enable_in` (новый ключ под DPAPI, `migrate`, возвращает код восстановления), `disable_in(dir, pw)` (все запечатанные файлы → обычные через `.plain` + rename, затем удаляется `vault.json`; при ошибке шифрование остаётся — смешанное состояние читается).
* API `vault_enable` → `{code}`, `vault_disable {password}` → `{decrypted}` (во время проверки — нельзя). `transfer::export`: без шифрования пакет не шифруется кодом.
* UI: `renderVault` — при выключенном шифровании только «Включить шифрование…» (окно с кодом и сохранением файла ключа), при включённом — «Выключить шифрование…»; `#lockBtn` скрыт, если шифрование выключено.

### Версия 1.12.2
* `set_password_in`: файл ключа без пароля в «Документах» не удаляется, а перезаписывается как v2 (под паролем); если `key_file` был пуст — указывает на него. API `vault_password` → `replaced_key_file`.

### Версия 1.12.1
* `vault::key_file_present` (режим file: сохранённый путь, затем корни дисков; файл сверяется с текущим ключом), `vault::lock_absent`, `vault::ABSENT` (закрыто из-за пропажи файла — без пароля откроется само; ставится и в `init`, если флешки нет). `lock_in` разрешён и в режиме file без пароля.
* API `vault_presence` → `{watch, present, locked_now|unlocked_now, state}`: файла нет — сохранить сессию и журнал, остановить проверку, `lock_absent` + `Core::forget_data`. UI опрашивает каждые 2,5 с при `S.vault.mode == "file"` (`applyVaultUi` читает `vault_status` в `S.vault`).
* `#lockBtn` виден всегда (у `.set-btn` был `display:flex` — атрибут `hidden` не действовал, кнопка молча ничего не делала); без пароля `lockNow` предлагает поставить пароль. `showLockScreen` без пароля — кнопка «Открыть файлом ключа».

### Версия 1.12.0 — пароль входа
* `crypto::hmac_sha256`, `crypto::pbkdf2` (тесты по RFC). `vault::Meta.pw: Option<Pw {salt, iter, sealed, check}>`, `Meta.autolock`; `PW_ITER` = 150 000. С паролем `wrapped` (DPAPI) не пишется, `init` оставляет папку заблокированной до `unlock_password` (режим account — `pw.sealed`, режим file — файл ключа v2 `{v:2, salt, iter, sealed}` + пароль). `check_pw` + `FAILS` (после 5 ошибок — пауза 30 с ×2ⁿ).
* `set_password_in(dir, new, old, code, rekey, autolock)`: `rekey_dir` — новый ключ, все запечатанные файлы папки данных перешифровываются (`.rekey` + rename, при ошибке откат); файл ключа без пароля в «Документах» перезаписывается под паролем (1.12.2); файл ключа перезаписывается как v2. `remove_password`, `verify_password`, `set_autolock`, `lock_in`, `read_key_file`/`KeyFile`, `key_from_file_pw`. Файл ключа v1 при пароле не принимается (`unlock_in`), код восстановления — принимается.
* API: `vault_password {password, old | code, rekey, autolock | remove}`, `vault_lock` (сохраняет сессию и журнал, `Core::forget_data` — пустые ws/journal и `restoring = true` до `reload_after_unlock`), `vault_unlock {password, key_file}`, `vault_autolock`; `vault_code`/`vault_save_key`/`vault_mode` принимают `password`. `state.vault_pw`.
* UI: `showLockScreen` (#lockScreen), `lockNow`, автоблокировка по бездействию (`lockAutoMin`), `#lockBtn`, Ctrl+L, `openPasswordSetup`, `showNewRecovery`, `askPassword`, блок пароля в `renderVault`.

### Версия 1.11.1
* UI: `openWorkTask` — режимы «Как в файле» (`doc_view` docx + `sliceVariantBlocks`: преамбула до первого «Вариант N» + раздел варианта, как `assign::split_variants`) и «Текстом» (`richText`: «а | б | в» → таблица, «=== … ===» → заголовок); localStorage `wtMode`. `pipeTablesHtml` — таблицы в подсвеченном тексте работы (только если `<mark>` не переходит между ячейками).
* `docview::docx_table`: `pct`/`w` (tblW), `ind` (tblInd); `dvTable` — столбцы в процентах от суммы gridCol, `max-width: 100%`, перенос длинных слов.

### Версия 1.11.0 — просмотр и правка документов
* `docview.rs` (новый): мини-DOM с позициями в исходном XML (`tree`, `El {start, end, open_end, kids}`), правки — заменой участков (`splice`), переупаковка `repack` (неизменённые части — `ZipArchive::raw` → `ZipWriter::add_raw` без пересжатия, изменённые — `add_deflate`).
  * Word: `docx_model` (блоки: абзацы `{pi, h, align, ind, list, runs[{r, t, b, i, u, s, color, sz, hidden, img}] , locked}`, таблицы с gridSpan/vMerge; нумерация из numbering.xml и из стиля; шрифт по умолчанию), `docx_save` (правки `[{pi, paras: [{runs}]}]`, пусто — удалить; копии абзаца без sectPr; `rpr_with` меняет только b/i/u/strike в порядке схемы `RPR_ORDER`; в ячейке/надписи остаётся пустой абзац). `pi` — номер `w:p` вне других `w:p` в порядке документа (`para_list`). Абзацы с рисунками, полями, ссылками, правками, формулами — `locked`.
  * Excel: `xlsx_model` (листы, `cells {A1: {v, raw, s, f, shared}}`, стили cellXfs, merges, ширины; до 3000×150), `xlsx_save` (`[{sheet, cells: {A1: "значение"}}]`, строка пересобирается целиком, `x_cell`: формула → `formula_en` (обратно к `office::formula_ru`, `office::func_en`), число, процент, дата для датированного стиля, иначе inlineStr; `fullCalcOnLoad`, calcChain удаляется).
  * PowerPoint: `pptx_model` (слайды, фигуры в % от слайда, заполнители — положение из макета/образца, группы, таблицы, картинки, заметки; `wpt` — ширина в пт), `pptx_save` (`[{slide, paras: [{pi, paras}]}]`, `a_rebuild`: атрибуты b/i/u/strike у a:rPr).
  * CSV/TSV (`csv_model` → модель как у листа Excel, `csv_save`), текст/код/HTML (`text_decode`/`text_encode`: utf8bom, utf8, cp1251, utf16le/be и CRLF/LF сохраняются; `TEXT_EXT`). `kind_of`, `model`, `save`.
* `zip::deflate` (фиксированные коды Хаффмана + LZ77), `ZipWriter::add_deflate/add_raw`, `ZipArchive::raw`, `ZipEntry.crc`.
* API `doc_view {path}` (модель + name, size, editable, work, task), `doc_save {path, edits | b64 (готовый PDF), out}` — резервная копия в `<data>/backups/docs`, запись `write_like` (зашифрованный файл остаётся зашифрованным, внешний — обычным), `Core::refresh_file` (перечитать текст работ и заданий с этим путём, `rebuild_sets`); `doc_restore {path, backup}`. `doc_save`/`doc_restore` — в `LOCKED_WHILE_RUNNING`.
* UI: `openDocView(path)` (любой элемент `[data-view-doc]`), `dvRuns`/`dvParaEdits`/`dvOrig` (абзацы contenteditable: Enter в Chrome копирует `data-pi` — так видны новые абзацы, прогоны помнят `data-rp="pi:r"`), `dvTable`, `dvSlide`, таблица (`drawSheet`: строка формул, ввод с клавиатуры, Tab/Enter), PDF (`drawPdf` на pdf.js + слой SVG: ink/hl/wo/text в координатах viewport scale 1; `pdfBuild` — `ui/vendor/pdf-lib.min.js` (MIT, 1.17.1): `convertToPdfPoint`, надписи — PNG ×4, т. к. стандартные шрифты PDF без кириллицы; поворот и удаление страниц), текст (`drawCode`, `mdToHtml`, HTML — iframe `sandbox=""`).

### Версия 1.10.0
* `Topic.no_two` (journal.rs; `copy_topic` объединяет): в `journal_view` список `no_two` (по `codes_all`) — у этих тем `missing_two` не ставится; `journal_topic set` без поля `no_two` сохраняет прежнее. UI: `#tpNoTwo`, столбец `data-tn2` в `editTopics`, пометка в шапке.
* `jimport::Opts.only_codes/only_dates` (None — всё); `run` возвращает `codes [{code, n, new, kind}]` и `dates [{date, note, n}]` до фильтра. API `journal_import_xlsx {only_codes, only_dates}`. UI — чипы `data-jc2`/`data-jd2`.
* Статистика: раздел `heat2` (тепловая карта с «2» за несданные, клетки `h-auto`, столбец «Было»), выгрузки docx/xlsx/html.
* `moodle_ws_push` переписан: журнал оценок Moodle (`gradereport_user_get_grade_items`, `iteminstance` или имя) — текущие `graderaw`/отзыв и число пунктов шкалы (`grademax`); шкала (grade < 0) → номер пункта (4: g−1, 5: g, 2: зачёт, иначе пропорционально); `markingworkflow` + `release` → `workflowstate=released` (`Ws::save_grade(.., workflow)`); отзыв — HTML по абзацам. Параметры: `map` (−1 — не отправлять), `only {код: [ФИО]}`, `comments {код: {ФИО: текст}}`, `feedback`, `feedback_add`, `only_changed`, `save_comments` (правки отзывов → `Entry.comment`). Ответ: `plan[].rows [{student, grade, value, moodle_now, moodle_fb, comment, violation, status new|change|same|no_user|scale}]`, `sent`, `checked` (подтверждено перечитыванием), `not_landed`, `comments_saved`, `book`. UI `moodlePush` — своё окно.
* `moodle::ics_items(text, tz_sec)` — экспорт календаря Moodle (VEVENT SUMMARY/DTSTART/CATEGORIES, переносы строк, «открывается»/«должно быть выполнено»/«(Тест закрывается)», напоминания об оценивании пропускаются). API `moodle_ics_dates {path, ics_course, groups, dry, overwrite, create}` — тот же код, что `moodle_ws_dates`, ответ + `courses`. UI: `datesPlanUi`, `openMoodleDates` (кнопка `#jDates`).
* `tools/mock_moodle.py`: задание 3 со шкалой и последовательностью оценивания, `iteminstance`, `workflowstate`.

### Версия 1.9.1
* `jimport`: `legend_marks` (что значат «•»/«*» по пояснениям книги → ai | plagiarism | mixed), `Opts.marks` (выбор в окне), пометка у оценки → `Entry.violation`; в сводке `marks {sym: {count, legend, meaning}}`, `violations`; студенты считаются один раз; новые записи — `file = "из Excel"`.
* Новое значение нарушения `mixed` («ИИ или списывание»): в `journal_view` идёт в `violations`, но не в `viol_ai`/`viol_copy`. UI `violName`.
* `journal_set {violation: none|ai|plagiarism|mixed}`; без поля — сохраняется прежнее нарушение записи (раньше правка его снимала). В `editCell` — выбор нарушения.

### Версия 1.9.0
* Посещаемость: `journal::Lesson {date, note}`, `Journal.lessons` (группа → занятия по дате), `Journal.attend` (группа → ФИО → дата → «+» | «+-» | «н» | «у»), `att_norm`, `set_lesson` (смена даты переносит отметки), `add_lessons`, `delete_lesson`, `set_mark`, `mark`; переименование и удаление группы и студента их учитывают. API `journal_lesson {group, date, old, note, issue[], remove}` (issue — темам дата выдачи = дата занятия), `journal_lessons_add {dates[], from_topics}`, `journal_marks {marks[] | date+all(+only_empty)}`; `schedule_apply {lessons[]}` добавляет занятия. В `journal_view`: у группы `lessons [{date, note, held, topics, present}]`, `lessons_held`; у студента `att`, `att_present`, `att_late`, `att_excused`, `att_missed`, `att_pct`; имена формул `посещено`, `пропущено`, `занятий`, `посещаемость`. UI: `S.jMode` (localStorage `jMode`), `attHtml`/`bindAttendance`, `editLesson`, `genLessons`, чипы занятий в `editTopic`.
* Вид темы `exam` (`journal::is_exam_text`, `auto_kind`): вне `avg`/`avg_works`/`avg_tests`, `avg_exam`, имена `итоговая`/`экзамен`/`аттестация`, список `оценки_итоговой`. В выгрузке — после «Долги», перед расчётными.
* `journal_view {missing_two}` — у просроченных тем без оценки «2» (`missing_two` в клетке), средние и формулы пересчитаны.
* Выгрузка: `journal_export {parts: [grades, twos, attendance], layout: one|sheets}`; `attendance_sheets`; `report::XBlock`/`XPage`/`xlsx_pages` (несколько блоков на листе, заливка «HEAD» — как шапка).
* `jimport.rs` (новый): блоки книги по шапке «Студент»/«ФИО» (`blocks`), оценки/посещаемость (`head_date`, `cell_grade`, `is_computed_head`), пропуск блока «несданные — это 2», столбцов с числами > 5 и расчётных; `run(j, bytes, opts, apply, start_year, now)`. API `journal_import_xlsx {path, group, dry, add_students, overwrite, grades, attendance, year}`. `schedule::xlsx_all` — публичная.
* Статистика: `JS_ANIM` (h/v/l/s), `animateCharts(root)` (Web Animations: столбцы, линии, точки, счётчики `[data-count]`, `[data-reveal]`; уважает prefers-reduced-motion) — тот же код вставляется в HTML-отчёт; `svgScatter`; графики `exam`, `att_lessons`, `att_students`, `att_vs_grade`; `statsHtml` — новая вёрстка (hero, sticky-меню со scroll-spy, reveal, тёмная тема, печать), без подписи о программе.

### Версия 1.8.0
* `schedule.rs` (новый): график занятий. `Row {date, kind, nums, topic, hours, part}`, `Schedule {title, head, semester, rows, parts}`; чтение `read_file` (docx — `docx_tables` с `gridSpan`/`vMerge` и подписями таблиц над ними; xlsx — все листы `xlsx_all`; csv/txt), `from_vision_text`/`read_photos` (`SYSTEM_VISION`, строки «ШАПКА:», «ЧАСТЬ:», « | »); `items` (ПР/ЛР/КР с подномером «4.1», тесты по словам, лекции; `split_topics` режет строки и склеивает переносы с маленькой буквы); сопоставление `keys_of` («пр:1», «тест:р1», «тест:итог», «txt:…»), `plan` (Opts: deadline next|days|same|none, tests_same, overwrite, create, part), `apply`; `from_journal`; вывод `to_docx`/`to_xlsx` (`part_label`: «Группа 1 — с … по … (пятница, 6 ч в неделю)»), шаблоны `template_docx/xlsx`. API `schedule_plan`, `schedule_apply` (отмена), `schedule_template`, `schedule_from_journal`, `schedule_export {path|dir}`; `sched_of`/`sched_json` в `api.rs`. UI `openSchedule` (вкладки load/create/export), `scDistribute` (раскладка тем по занятиям), черновик в localStorage `schedDraft`.
* `report.rs`: ячейка таблицы docx — несколько абзацев по `\n`, широкие столбцы (≥ 3000) — влево; `Block::SubBold`.
* Нарушения: в `journal_view` клетка `violation` — действующее нарушение (проверка или `comment_flags` ai_text/copy_text), `violation_own` — записанное; у студента `viol_ai`, `viol_copy`. `calc::Ctx.viol` (код → ai|plagiarism), функции `ии()/списано()/нарушения()` с темами/диапазонами, имена `ии`, `списано`. Выгрузка: `cols.viol_ai`, `cols.viol_copy`.
* `Journal::copy_topic(from, code, to, move)`, API `journal_topics_move {group, codes, to, move}` (перенос — с отменой). UI `moveTopics`.
* Moodle: `Ws::quizzes` (`mod_quiz_get_quizzes_by_courses`), API `moodle_ws_dates {course, groups, dry, overwrite, create, quizzes}` (allowsubmissionsfromdate/duedate|cutoffdate, timeopen/timeclose → issued/deadline в местном времени по `TZ_MIN`).
* Ход долгих операций: событие `busy {msg, done, total}` (`transfer::busy` в экспорте/импорте), UI `withProgress(title, fn(step), path)`. Заставка `#splash` в `index.html`: цвета из localStorage `bootLook` (пишет `applyTheme`), `splash(msg, frac)`/`splashDone()` в `init`.
* PDF: `pdfPageText(textContent)` — строки по y, куски по x, пробел по зазору, кусок внутри другого — вставка на месте (точки и цифры, которые Word/LibreOffice рисуют отдельно).
* Статистика: `JS_CHARTS` (id, название, пояснение), выбор `jsCharts`/`jsSecs` (localStorage), `svgGroupBars`, `svgHMulti`, выводы `insights()`, `JS_HOW`, отчёт `statsHtml`. `.modal-body` — `grid-auto-rows: max-content` (иначе прокручиваемые блоки сжимались до нуля — тепловая карта).

### Версия 1.7.0
* `calc.rs` (новый): формулы расчётных столбцов — лексер (числа с запятой, `[имя с пробелами]`, `;`/`,` между аргументами), разбор (сравнения, + - * / ^ %, вызовы, диапазоны `A:B`), значения `V::One(Option<f64>)`/`V::List`, функции (`сред`, `сумма`, `оценка`, `если`…), `Ctx { topics: [(код, оценка, вид)], names }`, `grade_of`, `norm`. Тест `formulas`.
* `journal.rs`: `Calc { name, expr, digits (-1 — оценкой), as_grade }`, `Journal.calcs` (сохранение, удаление/переименование группы), `rename_in_formula` при переименовании темы. Перенос: `calcs` в `journal_only/merge`.
* `journal_view`: `tv` (темы студента), имена (`все`, `работы`, `тесты`, `сдано`, `тем`, `долги`, `нарушения`, `пятерки`…, свои средние), `calc` у студента, `calcs` у группы (с `error`). API `journal_calcs {group, calcs, to}`, `journal_calc_test {group, expr, digits, index}`. Выгрузка: столбцы `calc` (`cols.calc`).
* `report.rs`: `Block::Image { png, w, h, caption }` (docx с `word/media`, `package_docx_img`). API `stats_export {format docx|xlsx, blocks|sheets}`, `save_b64`.
* UI: `openCalcs`, `calcPresets`, `calcCell`, `jHidden`/`openJournalCols` (localStorage `jHide`), `#jCalc`, `#jCols`, `th[data-calc]`. Статистика: `openJournalStats` (вместо `openJournalAnalytics`), `gradeStats`, SVG-графики `svgBars/svgHBars/svgStacks/svgLines`, `svgToPng` (canvas, белый фон).

### Версия 1.6.0
* `crypto.rs` (новый): ChaCha20-Poly1305 (RFC 8439, тесты по векторам), SHA-256, `key_from_code`, `random` (BCryptGenRandom / /dev/urandom), DPAPI (`protect_key`/`unprotect_key`, crypt32), `to_code`/`from_code` (base32 без похожих букв).
* `vault.rs` (новый): ключ на папку данных (`Slot`; файлы по пути — ключ своей папки), `vault.json` (`mode` account|file, `wrapped` — DPAPI, `check`, `key_file`, `recovery_shown`). Файлы `PVX1`+nonce+шифротекст. `write/read/read_to_string` (незашифрованные читаются как есть; заблокировано — запись запрещена), `plain_path` (копия для Word в «открытые-файлы», `clean_temp` при старте и выходе), `migrate`/`stats` (`PD_FILES`, `PD_DIRS`), файл ключа `.pvkey` (`key_from_file`, `save_key_file`, `set_mode`, `unlock(code, key_file)`), пакеты `PVP1` (`seal_pack`/`open_pack`, ключ из кода). Функции `_in(dir)` — для тестов (параллельные Core в тестах меняют «текущую» папку).
* Всё чтение/запись данных с ПДн — через `vault`: session/journal/lessons/remarks, archive, results, pages и транскрипты, moodle/ (zip и веб-службы), imgfit, meta, transfer. `Core::new`: `vault::init/clean_temp/migrate`; `cleanup_files` при блокировке не работает; `reload_after_unlock`. API: `vault_status/code/save_key/mode/unlock/encrypt_now`; `open_path` → `copy`. В `state_json`: `vault_locked`, `vault_shown`.
* Облако: `Provider::is_private()` (локальный вид + адрес этого компьютера/локальной сети); `grader::guard_out` — на всех вызовах модели (`chat_cancellable`, `ask_once`, `vision_text`): `Anon::apply` = известные ФИО + `anon::mask_people` (отчество, инициалы, подписи, «автор «…»») + контакты; картинки — только при `privacy.cloud_images` (по умолчанию нет; `NO_IMAGES_NOTE`); `vision_text(.., pd=true)` для фото списка — облаку отказ. `privacy.anonymize` больше не читается.
* Перенос: `Parts { works, groups, merge }`, `journal_only`, `journal_merge`, `session_merge`; пакет шифруется кодом восстановления (иначе одноразовым), `PACK_CODE` → UI `askPackKey`, импорт с `key_file`/`code` (`api::pack_code`). UI `openExport` — пункты по группе×заданию и группам журнала.
* Журнал: API `journal_topics_clear {group, codes}`, `journal_semesters {group, set}`; `journal_export` → `journal_sheet()` (одна таблица), `semesters` + `summary` (листы по семестрам и «Итог по семестрам»); `report::xlsx_sheets`/`XSheet`. UI: `editTopics` (все темы, столбец «Семестр», массовые действия), `semesterOf`, `semesterChoices`, `#jDelTopics`, `#jeSemMode`.

### Версия 1.5.6
* `UNDO_LABEL` (автоподсказка «Отменить» в `api()`) — только для `remove`, `clear`, `merge_works`. Вызовы, которые сами показывают сообщение с `undoLast` (`group_delete`, `journal_clear`, `journal_student`), в нём быть не должны — иначе два сообщения.

### Версия 1.5.5
* `Core::journal_add_scoped(group, set)` (`journal_add_current` = все); API `journal_add {only_group, only_set}` («Без группы» — работы без группы). UI: `#toJournal` берёт `S.filters.rGroup/rSet`; `#jAdd` — `askChoice` при нескольких группах.
* `Core::deadlines_to_journal(ws, ids, overwrite)` — `w.deadline` → `Topic.deadline` («YYYY-MM-DDTHH:MM», местное время по `TZ_MIN`), самый частый срок в «группа + задание». Вызов: `set_deadline` и `moodle_import` с `deadline` (overwrite), `journal_add_scoped` (только пустой).

### Версия 1.5.4
* API `work_task {id}` → `{code, title, variant, variants, task, key, general_key, hidden, task_files, key_files}`: вариант — `scan.variant_used` / `variant_shown()`; без варианта — все варианты с заголовками «=== Вариант N ===»; файлы — `ws.tasks` набора по `DocKind`, файл отдельного варианта (`text::find_variant(name)`) — только своего. В JSON работы — `assignment_has_key`.
* UI: `openWorkTask(id, "task"|"key")`, кнопки `[data-wtask]` в карточке; «Файлы работы» — всегда (и для одного файла), ссылки «в папке» (`open_path {select:true}`).

### Версия 1.5.3
* `meta.rs` (новый): `FileMeta` из `docProps/core.xml`, `app.xml`, `custom.xml`, примечаний (`word/comments.xml`, `xl/comments*.xml`, `ppt/comments/*`); `read(path)` с кэшем по mtime+размеру; `generator()` — `GENERATORS` (библиотеки и нейросети) + отпечаток шаблона python-docx (`created` 2013-12-23T23:15); `edited_after` — потом сохранён человеком в офисной программе; `summary()` — строка для отчёта и запроса.
* `detect::placeholders(visible, task_all)` — заготовки «[Вставьте скриншот]» и т. п. (`PH_START`, `PH_LINE`; круглые скобки и «» — только явные призывы; «[Скриншот 1]» без призыва — подпись, пропуск; есть в условии любого варианта — пропуск). Evidence `kind: placeholder`.
* `detect::meta_evidence(metas, words, task_all, template_gens, sc)` → `Scan.file_meta` и evidence `kind: meta`. `Core::foreign_author` → evidence `kind: author` (в признаки ИИ не идёт, а в `review`). `Core::quick_student` — имя без `scan` (`main_student` зовёт `scan`: не звать `student_of` из `scan` — переполнение стека).
* Запрос: «СВОЙСТВА ФАЙЛА (прочитаны из файла)» + пояснение. UI: раздел «Свойства файла» в карточке работы (`w.file_meta`).
* CSS: `.chip.solid-bad` с `!important` (стили swiss/news/terminal/soft обнуляли фон чипов); `.q-filters`/`.q-f-row` — `min-width: 0`.

### Версия 1.5.2
* Шаг «Проверка»: `S.checkGroup` + `S.checkSet` (id набора или `"__none"`, см. `setKey(w)`, `setShort`) — общие для кнопок запуска (`#runGroup`, `#runSet`), фильтров очереди (`#qfSet`, `#qfGroup`; `qfMatch` → `inCheckScope`), счётчиков (`renderCheckProgress`). Смена — через `syncCheckScope()` (заодно ставит `S.filters.rSet` для ведомости).
* Ведомость: `report::rows/docx/xlsx/csv(core, group, set)`, `report::set_matches`; API `report_preview` и `export` принимают `set`. UI `#rSet`; отзывы (`export_feedback`) — по `ids` выбранных работ.
* Группа новых работ: `S.addGroup = null` (не выбрана) | `"__folder"` (по папке, в API уходит `""`) | имя. `addGroupOptions`, `bindAddGroup`, `createGroupAsk` (`group_save` только для новой), `ensureAddGroup()` — окно выбора перед `addPaths` для works (и перед диалогом файлов в `bindPick`). Импорт из Moodle: «Выберите группу…» (`value=""`), без выбора не идёт. Класс `.select.need` — подсветка невыбранной группы.
* Журнал: `journal::mentions_copy` → флаг `copy_text` (ячейка `.gm.cp`, оранжевое кольцо); `journal_view` сливает флаги с `comment_flags(comment)` — старые оценки тоже помечаются. Импорт оценок Moodle возвращает `copied`. `journal_export` принимает `marks {violation, ai_text, copy_text, no_variant}` (UI `JEXP_MARKS`, `localStorage.jexpMarks`), легенда — только по выбранным.

### Версия 1.5.1
* `customStyleCss`: правила окна — `:root[data-cstyle] X:not(.pv X)`, превью своего стиля — `.pv[data-cstyle] X`. В `styles.css` у `.pv` свои `--r-s/--r-m/--r-l` и `--card-shadow: var(--theme-shadow)` (тема задаёт `--theme-shadow`, в том числе своя схема) — превью не наследуют переменные стиля окна.
* `.st-card .th-tools` видны всегда (кнопки своего стиля).

### Версия 1.5.0
* «Производительность» (настройки): `PERF_PRESETS` (low/normal/high), `perfNow`/`perfProfile`/`perfPatch`, `applyPerfUi` (классы `no-anim`, `no-fx`). Новые ключи `settings.perf`: `effects`, `thumbs`, `log_limit`, `poll` (секунды, 0 — выкл.). Остальные «крутилки» — существующие настройки (`concurrency`, `media.*`, `links.enabled`, `answer_style`, `double_check.when`, `archive.enabled`, `learn.examples`).
* `mcp::as_text_items` / `norm_tasks` — ошибки, признаки ИИ и пункты разбора приводятся к строкам (в `submit`, `preview_grade`, `attach_second_opinion`); в UI — `itemText`/`textItems` для старых результатов.
* Пример файла оформления: `LOOK_SAMPLE`, `showLookSample()` (кнопка `#lkSample`).

### Версия 1.4.4
* `office::formula_ru` — формула как в русском Excel (функции по `FUNCS_RU`, «,» → «;», десятичная запятая; строки в кавычках и 'листы' не трогаются, `_xlfn.` убирается); используется в `from_xlsx`. `XlsxFacts.funcs` — русские имена (`func_ru`). `excel_checks` вызывается и без набора заданий.

### Версия 1.4.3
* `perf::run_started` больше не предупреждает о видеопамяти (только журнал); `sample` добавляет к предупреждению о скорости строку о видеопамяти, если она ≥ 95 %. UI: `perfHtml` без красного; `loadPerf` каждые 10 с на шагах «Проверка» и «Журнал MCP»; переключатель `#sPerfWarn` в настройках («Уведомления»).
* Агентный режим: `grader::verdict_from_text` (JSON, `{"name":"submit_grade","arguments":…}`, `<tool_call>…`), два напоминания; ошибка с префиксом `NO_SUBMIT` → `check_one` переходит в прямой режим. Мок: `MOCK_MODE=agent_text|agent_texttool`.
* Excel: `XlsxFacts.places` (лист!диапазоны формул по столбцам) и `funcs`; `excel_checks` всегда кладёт в `excel_ok` «формул в книге: N; где: …; функции: …» (или «нет ни одной формулы»), в запросе — пояснение, что формулы могут стоять не там, где в образце.

### Версия 1.4.2 (варианты в журнале)
* API `journal_variants {group, variants: {ФИО: вариант|""}, merge}` — варианты без изменения списка (только студенты из списка; `merge: false` заменяет все; массовая раздача отменяется через «Отменить»). `journal_variants_export {path (.docx/.xlsx/.csv), group, order: list|az|variant, title?}`. `journal::ru_cmp` — алфавит с «ё».
* UI: столбец `td.jvar[data-var]` → `openVariantOne`; кнопка `#jVariants` → `openVariants` (предпросмотр, `dealVariants` + режимы `random_rep`, `same`; `orderNames`: list/az/za/shuffle); `exportVariants`.

### Версия 1.4.1
* `settings.perf.warn` (по умолчанию true; разрешено менять во время проверки) — `perf::warn_on` выключает предупреждения о скорости и видеопамяти (запись в журнал остаётся). В уведомлении `speed` — кнопка «Не предупреждать».
* CI: actions/checkout@v5, setup-node@v5, upload-artifact@v6, softprops/action-gh-release@v3 (Node 24).

### Версия 1.4.0
* `lessons.rs`: уроки (`lessons.json`: key = хэш работы, code, variant, model/teacher, why, model_said, sketch — до 300 основ слов) и банк замечаний (`remarks.json`). `Core::learn_from_override` вызывается из `set_override` (оценка ≠ `o.grade` → урок, иначе забыть); замечания — из `set_override` (комментарий), `feedback` save, `journal_set` (комментарий); «до правки» не считается, ФИО и обращения («Иван, …») отбрасываются. API: `lessons` (сводка, `action: clear`), `remarks` (`list`/`add`/`delete`, `id` или `code`, `all`).
* Примеры в запросе: MCP `get_teacher_examples(work_id)`; `get_grading_criteria` включает их, если `examples != false` (прямой режим передаёт false и ставит примеры после работы, перед автопроверкой — чтобы не ломать кэш начала запроса). `Core::teacher_examples_ws` — 3 примера (`settings.learn.examples`), отпечаток примеров входит в `fingerprint`.
* `answer_style: "short"` — дописывается к критериям (`criteria_text`), входит в отпечаток; `double_check.when: "disputed"` — вторые модели только если `grader::disputed` (оценка x,25…x,75, `ai_detected`, `ai_confidence` 0,35–0,8, `ai_suspect`).
* `grader::trial` / `trial_pick` — пробный прогон: `direct_verdict` + `mcp::preview_grade` без сохранения, состояние работы восстанавливается; API `trial_start {n|ids}`, `trial_stop`; события `trial_progress`, `trial_done`. `grader::TRIAL` блокирует `start_check`.
* `perf.rs`: замеры `perf::sample` (ответы от 80 токенов) по ключу «модель|работ одновременно», история `speed.json` (последние 40, медиана), предупреждение при скорости ≤ обычной/3 (уведомление `speed`, только локальные модели), `nvidia-smi` в начале проверки (≥ 95 % — предупреждение раз за запуск приложения). API `perf_info`.
* Пауза: `Core.pause`, `Workspace.paused` (+ `paused_fresh`), в session.json — `paused: true` у работы и `paused_fresh` в корне. API `pause_check`, `resume_check`, `pause_discard`; `state.paused`, `state.pausing`; `run_state.paused/left`.
* UI: в `app.js` нельзя обращаться к `S` на верхнем уровне выше его объявления (`const S` ~ строка 290) — это ломает весь интерфейс.

### Версия 1.3.5 (копии)
* `grader::find_copy_source`: кандидаты — пары `ws.plag` и `ws.team_dups`; условие — тот же набор, вариант, хэши страниц и ссылки, Жаккар шинглов без текста условия/эталона ≥ `COPY_SAME` (0,9) или одинаковый файл. Образец — только работа, проверенная нейросетью или взятая из кэша в этом же запуске (`checked`); если образец сейчас в другом потоке (`busy`) — копия один раз уходит в конец очереди (`waited`).
* `apply_copy`: `submit_grade` с `llm` образца → обычная финализация для копии (списывание, срок, ИИ, рубрика); в `review` первой строкой — откуда разбор. Вторые модели для копии не вызываются. Настройка `reuse_copies` (по умолчанию true).
* `plag_info`: «кто сдал раньше» — по `Work::submitted_at`.

### Версия 1.3.4 (время сдачи)
* `Work.submitted` — время сдачи, запомненное при загрузке (`file_time`: mtime, для `moodle/` — с поправкой на пояс); хранится в session.json (`submitted`). `submitted_at` берёт его, а время файла — только если поля нет. Раньше после импорта/копирования mtime = «сейчас» → все работы «позже срока» → правило «максимум 3».
* `transfer.rs`: в manifest у файла `mtime`, при импорте восстанавливается `set_modified`; если исходный файл (`orig`) на месте и совпадает байт в байт — используется он, копия не делается; файл в `data/`, уже лежащий на месте с тем же содержимым, не перезаписывается.

### Версия 1.3.3 (скорость)
* `imgfit.rs`: `dims` читает размер по заголовку (JPEG/PNG/GIF/BMP/WebP); `fit`/`fit_b64` — копия с длинной стороной `settings.media.max_side` (по умолчанию 1600, 0 — выкл.) в `pages/<fnv>_s<max>.jpg|png`. Windows — PowerShell + System.Drawing (скрипт `pages/_shrink.ps1`, только ASCII, параметры через `PV_*` в окружении, поворот по EXIF), иначе ImageMagick `convert`. Ошибка — уходит оригинал. Подключено в распознавании страниц (`grader.rs`) и в `vision_text` (задание с фото, список с фото).
* `build_direct_prompt_with`: порядок — критерии → условие → эталон → признаки ИИ и ловушки → работа (шапка, текст, ссылки) → автопроверка → финальная просьба. Общая часть для работ одного варианта одинакова — сервер берёт её из кэша.
* `grader::order_by_variant`: очередь проверки сортируется по (набор заданий, вариант), внутри варианта порядок прежний.

### Версия 1.3.2 (исправления)
* `journal_roster` с пустым списком убирает студентов, варианты и пары, но не группу (`ensure_group`); `group_save` без `old_name` и с `roster` не трогает существующую группу (`Journal::has_group`), переименование в занятое имя запрещено.
* `group_delete` с `works: true` удаляет и работы группы из текущей проверки (иначе группа возвращается в списки).
* `journal_add_current`: работа без группы пишется в «Без группы»; `journal_view` пропускает пустые имена групп.
* UI: копирование через `copyText` (запасной путь через `execCommand`); `($("#id") || {}).innerHTML = …` — запись в элемент, который мог исчезнуть после `await`.

### Версия 1.3.1
* Никаких системных окон для вопросов: `askConfirm` — модальное окно в приложении. Событие ядра `notify` main.rs пересылает в окно как `notice` (`showNotice`), уведомление Windows — только если окно не перед глазами (кроме `test`).
* Папка данных переносится: `data_dir_move` копирует данные и пишет `moved_to.txt` в стандартную папку (`core::standard_data_dir`, `moved_dir`); переносной режим важнее.
* Журнал: порядок строк — только в интерфейсе (`JSORT`, `sortStudents`, localStorage `jSort`); раздача вариантов «по алфавиту».
* Свои стили: `settings.custom_styles` [{id, name, base, opts}], CSS — `customStyleCss` под `:root[data-cstyle]` и `.pv[data-cstyle]`, `data-skin`/`data-style` — стиль-основа.

### Версия 1.3: Moodle напрямую, рубрика, история
* `moodle_ws.rs` — REST веб-служб Moodle (`Ws::call`, `get_token` через login/token.php, `grade_rows` → строки как у экспорта журнала оценок, `save_grade`). API: `moodle_ws_connect|disconnect|courses|course|fetch|grades|push`. Ключ — `settings.moodle_ws.token` (в экспорт без «ключей» не попадает). `moodle_ws_fetch` складывает ответы в папку как у архива «Скачать все ответы» и вызывает `moodle_import`; `moodle_ws_grades` подаёт строки в `moodle_import_grades` (`p.rows`, `p.scales`).
* Тема журнала помнит заголовок и шкалу Moodle (`Topic.moodle`, `mscale`) и короткое имя (`short`, `journal::auto_short`); `moodle::export_gradebook_named` выгружает под ними.
* Рубрика: `core::Rubric` (`settings.rubrics[set.id]`), `Rubric::apply` в `refinalize` и `mcp::submit` — оценка по сумме баллов (`llm.rubric*`, `model_grade`); текст для модели — `get_grading_criteria` с `work_id`; критерии входят в отпечаток кэша. API `rubric_set` пересчитывает проверенные работы.
* `history.rs`: сверка (`calibration.json`, `cal_add` в `journal_add_current`, `cal_summary` → API `calibration`) и архив прошлых лет (`archive/<id>.txt`: мета + шинглы; `arc_matches` в `compute_plagiarism` → `Workspace.archive_hits`, работа: `archive_hits`). API `archive_summary|list|add_paths|delete`.
* Отчёты: `journal_debtors`, `journal_student_report`, `defense_plan`, `defense_candidates`; напоминания `reminders_check` (вид уведомления `deadline`, отправленные — `settings.reminders.sent`).
* Копии в свою папку: `Core::backup_external` (`settings.backup.dir`), из `backup_daily`/`backup_now`. Переносной режим: `core::portable_dir()` (рядом с exe `portable.txt` или `Данные/settings.json`), `rewrite_moved_dir` + `data_dir.txt` чинят пути после переезда; API `portable_info|portable_enable`.
* CI: задание `ui` (Linux) — тесты ядра и `tools/ui_smoke.js` (devserver + Chromium, вымышленные данные); `windows` — сборка, необязательная подпись (`SIGN_PFX_BASE64`/`SIGN_PFX_PASSWORD`), установщик и его тихая установка/удаление. Моки: `tools/mock_llm.py` (понимает рубрику), `tools/mock_moodle.py`.

### Версия 1.2: журнал, темы, Moodle
* `journal.json` (version 2): `entries` + `topics` (группа → шифр → `Topic {kind: work|test|custom|"", title, subject, semester, issued, deadline, note, unit}`) + `averages` (группа → [(название, [шифры])]). Пустой `kind` — по названию (`journal::auto_kind`: «тест», test, quiz, опрос). `custom` не идёт в средние и долги.
* Долг: тема не `custom` и (у кого-то уже есть оценка или прошёл срок). Семестр по дате выдачи (`semester_of_date`: сен–янв — 1-й, фев–авг — 2-й).
* Запись в журнал только вручную: `journal_add_current`; `settings.journal_auto` по умолчанию `false`.
* Срок из календаря работает как срок работы: `Core::deadline_of(ws, w)` (используется в `refinalize` и `mcp::submit_grade`).
* API: `journal_view {f_semester, f_subject}` (фильтры называются так, потому что `subject` занят полезной нагрузкой импорта и тем), `journal_topic`, `journal_fill {group, codes, grade}`, `journal_averages`, `journal_calendar`, `set_subject {set, subject}`, `group_delete {name, entries}`, `journal_export {cols}`.
* Moodle: `moodle::column_info` разбирает заголовки «Задание: …»/«Тест: …» и вид в последних скобках (Значение, Проценты, Буква, Отзыв); `import_grades_as(rows, code, prefer)`; `export_gradebook_full(…, feedback, sep)`; `journal::mentions_ai` помечает отзыв (`Entry.flag = "ai_text"`).
* CSV: `settings.csv_encoding` (`utf8bom` | `utf8` | `cp1251`, `moodle::encode_csv`), `settings.csv_sep`.
* Уведомления: `main.rs::register_toast_id` пишет AUMID (`identifier`) в `HKCU\Software\Classes\AppUserModelId` — без этого Windows не показывает уведомления у неустановленного exe.
* Файлы удаляются вместе с работами/заданиями/группами: `Core::cleanup_files()`.

### Репозиторий и релизы
* GitHub: `ASpezio/Proverka-Zadaniy`. В репозиторий уходит только код: без данных преподавателя, работ, журналов, сборок (`.gitignore`).
* В тестах, примерах и документации — **только вымышленные ФИО** (Лесовиков, Громобоева, Пряничков…).
* Релиз: поднять версию в `src-tauri/Cargo.toml` и `tauri.conf.json` и отправить в `main` → GitHub Actions соберёт `ProverkaZadaniy.exe` и `Proverka-Setup.exe` и, если такой версии ещё нет, создаст релиз `vX.Y.Z`.

## Правила оценки (`Core::finalize`)

Если есть результаты Access или MCP со статусом `pass` или `fail`, метод `subject::apply` усредняет текущую оценку и `2 + 3 × доля пройденных проверок`. Статус `review` исключается из расчёта и требует внимания преподавателя. Ошибка чтения самой базы прерывает проверку этой работы.

1. Базовая оценка — `grade` от модели (2–5); при двойной проверке — по `double_check.policy` (`primary`/`min`/`avg`), расхождение больше `max_diff` → флаг `review`.
2. `settings.caps` (шаблоны через `|` по имени файла и группы): `mode = "max"` → не выше `max`, `mode = "minus"` → минус `max` баллов, не ниже 2.
3. `settings.rules`: `min_words {enabled, words, max}`, `screenshots {enabled, max}` (если `scan.task_needs_images` и в работе нет изображений), `wrong_variant {enabled, max}`; плюс `variant_missing_cap` и `completeness_rules` (< 34 % → 2, < 60 % → максимум 3).
4. Если `penalties.enabled`: сильная улика (`ai_markers`) → 2; `ai_detected` модели с уверенностью ≥ `ai_confidence` (`ai_model`) → 2; `ai_multi` — разных средних/сильных улик ≥ `ai_multi_count` → 2; `injection` — приписка для проверяющей нейросети → 2; совпадение ≥ `plagiarism_threshold` (`plagiarism`) → 2, но с учётом `Core::plag_info`: группа одинаковых (связные пары `ws.plag`) размером ≤ `plagiarism_allowed` зачитывается; при `plagiarism_over = "first"` зачитываются первые `plagiarism_allowed` по mtime файла (Moodle `unzip` выставляет mtime из zip, `ZipEntry.mtime`). `compute_plagiarism` и смена `penalties` вызывают `refinalize_plag`. В `detect::plagiarism` почти одинаковые работы (≥ 85 %) объединяются, прежде чем считать «частые» шинглы.
5. Ручная оценка преподавателя (`override_grade`) всегда главнее.
6. Оценки — `f64` с шагом 0,5 (`settings.half_grades`, `core::norm_grade`, вывод через `core::fmt_grade` → «4,5»).
7. Доводы модели об ИИ сверяются с текстом (`Core::verify_model_evidence`): без подтверждения вывод модели не учитывается.
8. `penalties.decide = "ask"`: вместо «2» — `Outcome.ai_suspect` (оценка по содержанию, признаки с фрагментами), решение преподавателя в `Outcome.ai_decision` (`keep`/`two`), метод `api::ai_decide`, пересчёт `Core::refinalize`. `finalize` возвращает `Verdict`.

## Соглашения
* Весь пользовательский текст на русском. Комментарии в коде тоже на русском.
* **Редактируйте `ui/app.js` точечно. Не читайте файл целиком.** Ищите нужные функции, обработчики и вызовы API через `rg -n`, открывайте только относящиеся к задаче фрагменты. UI работает без сборщиков. Экранируйте данные в HTML через `esc()`. Методы ядра вызывайте через `api(method, payload)`.
* **Балльная рубрика у новых заданий по умолчанию выключена.** Без неё действуют общие правила, ключ и предметные эталоны. Сохраняйте совместимость со старыми `settings.rubrics[set.id]` с заполненными `items` без поля `enabled`. Они остаются активными. При `enabled: false` сохраняйте настройки критериев для повторного включения.
* **Справочник компетенций, индикаторов и результатов принадлежит дисциплине.** Храните его в `settings.learning_catalogs[subject]`, а выбор для задания — в `settings.learning_links[set.id]` как `{subject, codes}`. Выбор действует независимо от балльной рубрики. Поддерживайте три структуры РПД.
  * ФГОС 3++ — компетенция `ОПК-6`, индикаторы `ИДОПК-6.1` и `ИДОПК-6.2` с полем `parent`, дескрипторы «Знает / Умеет / Владеет».
  * СПО — коды `ОК 01` и `ПК 1.4` с внутренними пробелами и общими для группы кодов знаниями и умениями.
  * ФГОС СОО — личностные Л1–Л8, метапредметные М1–М8 и предметные П1–П10 с описаниями. ОК и ПК не обязательны.
* Дизайн: «тетрадь в клетку + красная ручка + УФ-лампа»; темы — см. «Оформление». Класс `.empty` занят пустыми состояниями — у `.grade.empty` padding сброшен. Звуки синтезируются WebAudio в модуле `SND` (`settings.sound`, `settings.sound_volume`). Шрифты Lora (заголовки, оценки) и Inter (интерфейс) лежат локально в `ui/fonts` (OFL). Оценки рисуются SVG-штрихом (`gradeSvg`).
* Не ломайте формат `session.json` и `settings.json`: новые ключи добавляйте в `settings::defaults()`, слияние происходит через `settings::merge`.
* После изменений в `engine` прогоните `tools/devserver` (`cargo test`, `check`), затем `Собрать.bat` (или `tools\ci-build.bat`) и посмотрите `build.log`.
* Tauri 2: глобальный API включён (`withGlobalTauri`), разрешения в `src-tauri/capabilities/default.json` (`core:default`, `dialog:default`, `notification:default`). Release-сборка обычным `cargo build --release` работает благодаря фиче `custom-protocol` по умолчанию в `Cargo.toml`.

## Идеи для развития
* Распознавание скриншотов в работах (мультимодальные модели: передавать изображения из `word/media`).
* Скрытый текст в PDF (цвет заливки через pdf.js `getOperatorList`).
* Экспорт ведомости по шаблону вуза, несколько групп в отдельных листах XLSX.
* Шаблоны ведомости вуза; несколько групп в отдельных листах XLSX.
* Автор: Spezio, вопросы — Telegram @ASpezio (показывается в приложении).
