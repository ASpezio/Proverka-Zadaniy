# Проверка заданий

[![CI: сборка и проверки основной ветки](https://img.shields.io/github/actions/workflow/status/ASpezio/Proverka-Zadaniy/release.yml?branch=main&label=CI)](https://github.com/ASpezio/Proverka-Zadaniy/actions/workflows/release.yml?query=branch%3Amain) [![Последний выпуск](https://img.shields.io/github/v/release/ASpezio/Proverka-Zadaniy?label=release)](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest) · [English](README.en.md)

Программа для преподавателей на Windows: проверяйте работы по условию и рубрике, сверяйте замечания с исходным файлом и переносите оценки в журнал группы. Модель предлагает балл, последнее слово за вами. Посещаемость, ручные оценки и экспорт в Excel работают без модели.

**[Скачать для Windows x64](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest/download/Proverka-Setup.exe)** · [Посмотреть программу в действии](https://aspezio.github.io/Proverka-Zadaniy/#demo) · [Справочник преподавателя](https://aspezio.github.io/Proverka-Zadaniy/handbook.html)

<a href="docs/screenshots/report.png"><img src="docs/screenshots/report.png" width="680" alt="Ведомость восьми работ: у четвёртой предложена пятёрка, но одна цитата не подтвердилась"></a>

В четвёртой строке предложена «5», но одна из двух цитат не нашлась в работе. Откройте строку и сверьтесь с оригиналом, прежде чем записать оценку. На снимке и во всех примерах вымышленные студенты.

### Первая проверка за пять шагов

1. Установите приложение на Windows 10/11 x64 с WebView2. При первом запуске выберите задачу, защиту, формат журнала (JSON или SQLite) и удобное оформление. Формат можно не менять; для журнала подключение к ИИ не нужно. [Отдельные редакции](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest).
2. В **Заданиях** добавьте условие и, если есть, эталон. Для свободной проверки выберите **Без задания**.
3. В **Работах студентов** добавьте пробный файл. Проверьте автора, группу и семестр.
4. В **Нейросеть и MCP** подключите OpenAI, Anthropic или локальную Ollama через мастер. Проверьте, куда уйдут материалы, затем запустите проверку.
5. В **Ведомости** откройте результат. Кнопка **Обсудить с моделью** позволяет уточнить: «Как студент получил скидку 120 ₽?» [Пример диалога](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-chat). После сверки перенесите оценку в журнал.

По умолчанию «Написать ИИ» открывается в основном окне. «Отделить» переносит тот же диалог в отдельное окно, «Прикрепить» возвращает его обратно. Режим можно выбрать в настройках.

**Хранение журнала:** JSON остаётся по умолчанию. В мастере первого запуска или в настройках можно явно перенести незашифрованный журнал в SQLite с проверенной копией и обратным переносом. Защищённые профили не переводятся в открытую БД. [Подробнее](https://aspezio.github.io/Proverka-Zadaniy/platform.html#sqlite-working-storage).

**Просмотр презентаций:** фон, цвета, фигуры и SmartArt можно сверять во встроенном макете. Для точного статического кадра нажмите «Вид PowerPoint» и получите снимок из уже открытой сохранённой презентации либо выберите локальный PNG-экспорт. Текст и оценки остаются отдельными. [Что поддерживается](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-presentation).

**Сравнение работ:** различия значений в книгах Excel видны по адресам ячеек. Общие формулы и служебные подписи не доказывают списывание. [Как сверять работы](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-comparison).

Ведёте журнал в Excel? Откройте **Журнал группы → Из Excel…** и проверьте соответствие колонок и семестров перед импортом.

[Указатель тем](https://aspezio.github.io/Proverka-Zadaniy/search.html) · [Архитектура](ARCHITECTURE.md) · [Как помочь](CONTRIBUTING.md) · [Планы](ROADMAP.md) · [Изменения](CHANGELOG.md) · [Сообщить об уязвимости](SECURITY.md)
