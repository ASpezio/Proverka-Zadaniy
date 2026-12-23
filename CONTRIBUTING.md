# Первый вклад

**Путь пользователя:** [сайт](https://aspezio.github.io/Proverka-Zadaniy/) → [справочник](https://aspezio.github.io/Proverka-Zadaniy/handbook.html). **Путь разработчика:** [архитектура](ARCHITECTURE.md) → [первое изменение на стенде](https://aspezio.github.io/Proverka-Zadaniy/start.html) → [правила границ модулей](AGENTS.md). Код и интерфейс используют русский язык; обсуждать изменения можно и на английском.

## Воспроизвести без настоящего журнала

Нужны Rust с Cargo, Node.js с npm, Python 3 и Chromium для Playwright. Установщики собираются отдельно на Windows. В новой копии репозитория запустите:

```sh
cargo test --locked --manifest-path tools/devserver/Cargo.toml
cargo build --release --locked --manifest-path tools/devserver/Cargo.toml
npm install --no-save --package-lock=false playwright@1.47.2
npx playwright install chromium
node tools/excel_to_journal_e2e.js
```

Последняя команда сама создаёт учебный XLSX и временный профиль, запускает стенд и тестовый локальный ответчик. В Chromium файл проходит через «Работы студентов» и «Проверку», оценка попадает из ведомости в журнал. Затем через «Настройки» восстанавливается снимок: новая ячейка исчезает, ранее выполненная проверка остаётся. Ключ, Office и доступ к модели не нужны. На минимальном Linux для браузера может потребоваться `npx playwright install --with-deps chromium`.

Для ручного запуска из корня: в PowerShell задайте `$env:PROVERKA_DATA = Join-Path $env:TEMP ("pz-test-" + [guid]::NewGuid())`, в Bash — `export PROVERKA_DATA="$(mktemp -d)"`. Затем `cargo run --release --manifest-path tools/devserver/Cargo.toml -- serve 8790 ui`. Откройте показанный локальный адрес. Не направляйте стенд в действующий профиль и не прикладывайте его к issue.

## Что реально проверяет CI

| Команда из корня | Условие успеха |
|---|---|
| `python3 tools/quality/rust_gate.py fmt` | Новые Rust-файлы отформатированы. Список ранее неотформатированных файлов открыт в [базовой линии](tools/quality/rust-debt.json). |
| `python3 tools/quality/rust_gate.py clippy` | Ядро и тестовые цели devserver компилируются; число предупреждений не растёт для каждой пары файл + правило. Для воспроизводимости обе проверки используют Rust 1.100.1 с компонентами rustfmt и clippy. |
| `npm ci --prefix tools/quality --ignore-scripts && npm --prefix tools/quality run typecheck` | JSDoc проверяется реальным `tsc --checkJs`, без генерации JS. Строгий охват пока ограничен файлами в [tsconfig](tools/quality/tsconfig.json), не всем монолитным UI. |
| `cargo audit --file src-tauri/Cargo.lock` и то же для `tools/devserver/Cargo.lock` | По текущей RustSec-базе не осталось блокирующих известных уязвимостей зависимостей. Это не аудит исходного кода приложения. |
| `cargo deny --manifest-path src-tauri/Cargo.toml --config tools/quality/deny.toml check sources` | Только разрешённые источники зависимостей. Проверяется и манифест devserver; лицензии этим правилом не оцениваются. |
| В `tools/devserver`: `cargo llvm-cov --locked --lcov --output-path coverage.lcov` | Запущены тесты переносимого ядра, получен LCOV. Показатель не относится ко всему Windows-приложению; порог не назначен без исходного измерения. |

Версии анализаторов и загрузка артефактов перечислены в [quality.yml](.github/workflows/quality.yml). Исторические предупреждения видны в CI; нельзя добавлять исключения ради зелёной галочки. При переносе неизменённого блока можно обосновать перенос старого лимита с исходного пути; новые предупреждения исправляются.

## Прежде чем открыть pull request

1. Опишите наблюдаемое отклонение и ожидаемый результат на одном вымышленном примере. Для ошибки используйте [форму](https://github.com/ASpezio/Proverka-Zadaniy/issues/new/choose).
2. Сохраните разделение редакций. Покажите и успешный сценарий, и отказ/отмену. Не отправляйте реальные ключи, записи микрофона, оценки, ФИО и профили преподавателей.
3. Для изменений интерфейса приложите кадр с демонстрационными данными. Для формата проверьте отдельно просмотр и данные, доступные модели.
4. Обновите соответствующую главу сайта и раздел «Не выпущено» в [CHANGELOG](CHANGELOG.md). Если поменялась граница модулей или процедура проверки, обновите AGENTS. README нужен только для начала работы.
5. Укажите точные команды, ОС и то, что не проверено. Для Windows-сборок дождитесь Actions. Релиз оформляется из `main`, не из рабочей ветки.
