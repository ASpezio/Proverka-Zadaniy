# Assignment Review & Gradebook

[![CI: main branch build and checks](https://img.shields.io/github/actions/workflow/status/ASpezio/Proverka-Zadaniy/release.yml?branch=main&label=CI)](https://github.com/ASpezio/Proverka-Zadaniy/actions/workflows/release.yml?query=branch%3Amain) [![Latest release](https://img.shields.io/github/v/release/ASpezio/Proverka-Zadaniy?label=release)](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest) · [Русский](README.md)

A Russian-language Windows app for teachers. Review submissions against an assignment and rubric, check comments against the student's file, then record the grade in your class gradebook. The model suggests a grade; you decide. Attendance, manual grades and Excel export work without a model.

**[Download for Windows x64](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest/download/Proverka-Setup.exe)** · [Explore the interface](https://aspezio.github.io/Proverka-Zadaniy/#demo) · [Teacher handbook (Russian)](https://aspezio.github.io/Proverka-Zadaniy/handbook.html)

<a href="docs/screenshots/report.png"><img src="docs/screenshots/report.png" width="680" alt="Results for eight sample submissions. The fourth has a proposed grade of five and a warning about an unverified quotation."></a>

The fourth submission has a proposed **5 out of 5**, but one of the model's two quotations wasn’t found in the work. Open that row to check the original before recording the grade. All students shown in screenshots and examples are fictional.

### Try one submission

1. Install the app on Windows 10/11 x64 with WebView2. On first launch, choose your workflow, data protection, gradebook format (JSON or SQLite) and appearance. You can keep the current format; a gradebook needs no model. [Gradebook-only and review-only editions](https://github.com/ASpezio/Proverka-Zadaniy/releases/latest) are also available.
2. In **Задания** (Assignments), add the task and an optional reference answer. For a review without an assignment, choose **Без задания**.
3. Open **Работы студентов** (Submissions), add a sample file and check its author, group and semester.
4. In **Нейросеть и MCP** (Model & MCP), use the setup wizard for OpenAI, Anthropic or local Ollama. Check the destination before sending any material and start the review.
5. In **Ведомость** (Results), open a submission. Choose **Обсудить с моделью** to ask, for example, “How did the student calculate the 120-ruble discount?” [See the conversation](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-chat). Verify the result before transferring the grade.

The AI chat starts inside the main window. Use **Отделить** (detach) or **Прикрепить** (dock) to move the same conversation and draft, or choose the preferred layout in Settings.

**Gradebook storage:** JSON remains the default. In the first-run wizard or Settings, an unencrypted gradebook can be explicitly migrated to SQLite with a verified backup and a return path. Protected profiles are not moved to an unencrypted database. [Details in Russian](https://aspezio.github.io/Proverka-Zadaniy/platform.html#sqlite-working-storage).

Already keeping grades in Excel? Open **Журнал группы → Из Excel…** and review the column and semester mapping before importing.

[Topic index](https://aspezio.github.io/Proverka-Zadaniy/search.html) · [Architecture](ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [Roadmap](ROADMAP.md) · [Changelog](CHANGELOG.md) · [Report a vulnerability](SECURITY.md)

Inspect slide backgrounds, theme colors, shapes, SmartArt and saved chart data in the PPTX preview. For a faithful static view, request an image from the same saved presentation already open in PowerPoint or import locally exported PNG slides. Text extraction and grades remain separate. [Presentation guide (Russian)](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-presentation).

Compare Excel submissions by cell address; shared formulas and extractor labels do not establish plagiarism. [Comparison guide (Russian)](https://aspezio.github.io/Proverka-Zadaniy/checking.html#checking-comparison).
