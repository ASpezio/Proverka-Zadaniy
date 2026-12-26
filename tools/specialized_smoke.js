// Проверяем настоящие сборки, не подмену app_mode или ответов API.
// Из корня: node tools/specialized_smoke.js [devserver-full devserver-checking devserver-journal]
// Команды сборки — в задании ui / release.yml. Данные и ответы модели вымышлены.
"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const { chromium } = require("playwright");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-specialized-"));
  const { server, close } = require("./audit_smoke_server")();
  const data = path.join(temp, "profile");
  const errors = [];
  let browser, calls = 0;
  const model = http.createServer(async (req, res) => {
    res.setHeader("Content-Type", "application/json");
    res.setHeader("Connection", "close");
    if (req.method !== "POST") return res.end('{"data":[]}');
    for await (const _ of req) { /* только вымышленная работа */ }
    calls++;
    const reply = { grade: 5, completeness: 100, summary: "Сумма верна.", tasks: [{ n: "1", status: "верно", comment: "Проверено" }],
      ai_detected: false, ai_confidence: 0, ai_evidence: [], errors: [], rubric: [], variant: "" };
    res.end(JSON.stringify({ choices: [{ finish_reason: "stop", message: { role: "assistant", content: JSON.stringify(reply) } }] }));
  });
  const targets = {};
  const editions = ["full", "checking", "journal"];
  const group = "ТЕСТ-3", student = "Пробников Макар", code = "ПР 1", teacher = "Примеров Ян";
  const file = path.join(temp, student + ".txt");
  const saved = name => fs.readFileSync(path.join(data, name));
  const readGrade = async api => (await api("journal")).groups.find(g => g.name === group).students
    .find(s => s.name === student).cells[code].grade;
  const start = async (name, dir = data) => {
    const { program, ui } = targets[name];
    process.env.PV_UI_DIR = ui;
    const source = await server(dir, program);
    const settings = (await source.api("state")).settings;
    assert.equal(settings.app_edition, name);
    assert.equal(settings.app_mode, name);
    if (name !== "full") {
      await assert.rejects(source.api("set_app_mode", { app_mode: "full" }));
      const after = (await source.api("state")).settings;
      assert.equal(after.app_mode, name);
      assert.equal(after.app_edition, name);
    }
    return source;
  };
  async function open(source, name, first = false) {
    const page = await browser.newPage({ viewport: { width: 1250, height: 850 }, reducedMotion: "reduce" });
    page.setDefaultTimeout(60000);
    page.on("pageerror", e => { errors.push(name + ": " + e.message); console.error(e); });
    page.on("response", r => {
      if (!r.ok() && ["script", "stylesheet"].includes(r.request().resourceType())) errors.push(r.url() + ": " + r.status());
    });
    await page.goto(source.base + (first ? "/?firstrun" : "/"));
    await page.waitForFunction(mode => document.body.dataset.appMode === mode, name);
    const modules = await page.evaluate(() => ({
      viewer: typeof window.openDocView === "function", charts: typeof window.svgBars === "function",
      files: performance.getEntriesByType("resource").map(r => new URL(r.name).pathname),
    }));
    assert.equal(modules.viewer, name !== "journal", name+": окно просмотра");
    assert.equal(modules.charts, name !== "checking", name+": диаграммы журнала");
    assert.ok(modules.files.includes("/modules/start.mjs"), name+": нет нативной точки входа");
    assert.equal(modules.files.some(p=>p.startsWith("/modules/checking/")), modules.viewer);
    assert.equal(modules.files.some(p=>p.startsWith("/modules/journal/")), modules.charts);
    if (first) {
      await page.locator("#frOk").waitFor();
      if (name === "journal") assert.equal(await page.locator('input[name="frP"]:visible').count(), 0);
      await page.click("#frOk");
      if(await page.locator('input[name="frV"][value="off"]').count())await page.check('input[name="frV"][value="off"]');
      await page.click("#frOk");
      if(name!=="checking"){await page.locator('[name=frStorage][value=keep]:checked').waitFor();await page.click("#frOk");}
        else assert.equal(await page.locator('[name=frStorage]').count(),0);
        await page.locator("#frStyle").waitFor();await page.click("#frOk");
        await page.locator("#frOk").waitFor({ state: "detached" });
    }
    await page.locator("#view .page-head").waitFor();
    if (first) {
      await page.locator(name === "journal" ? "#jNewGroup" : "#photoTaskBtn").waitFor();
      const screen = await page.evaluate(() => ({
        mode: document.body.dataset.appMode,
        steps: Array.from(document.querySelectorAll("#steps .step[data-view]"), el => el.dataset.view),
        journal: !!document.querySelector("#view #jNewGroup") && !!document.querySelector("#view #jImp"),
        checking: !!document.querySelector("#view #photoTaskBtn") && !!document.querySelector("#view #addTaskSemester")
      }));
      assert.equal(screen.mode, name);
      assert.equal(screen.journal, name === "journal");
      assert.equal(screen.checking, name === "checking");
      assert.equal(screen.steps.includes("journal"), name === "journal");
      assert.equal(screen.steps.includes("check"), name === "checking");
    }
    const steps = await page.locator(".step[data-view]:visible").evaluateAll(items => items.map(el => el.dataset.view));
    if (name === "journal") {
      assert.deepEqual(steps, ["journal"]);
      assert.equal(await page.locator("#modelPill:visible,#jAdd:visible").count(), 0);
    } else {
      assert.ok(steps.includes("check") && steps.includes("report"));
      assert.ok(!steps.includes("journal"));
    }
    assert.equal(await page.locator(".rail-foot #docsBtn").count(), 0);
    await page.click("#setBtn");
    const about = page.locator("#drawer.on #sAbout");
    await about.getByRole("heading", { name: "О программе", exact: true }).waitFor();
    await page.route("**/api/open_url", route => route.fulfill({ json: { ok: true } }));
    const [opened] = await Promise.all([
      page.waitForRequest(r => r.url() === source.base + "/api/open_url" && r.method() === "POST"),
      about.getByRole("button", { name: "Документация", exact: true }).click()
    ]);
    assert.equal(opened.postDataJSON().url, "https://aspezio.github.io/Proverka-Zadaniy/");
    await page.unroute("**/api/open_url");
    assert.equal(await page.locator("#sMode,#sModeApply").count(), 0);
    assert.doesNotMatch(await page.innerText("#drawerBody"), /\bundefined\b/);
    if (name === "journal") assert.equal(await page.locator("#sPerf:visible,#sSubjects:visible").count(), 0);
    await page.click("#drawerClose");
    await page.locator("#drawer.on").waitFor({ state: "detached" });
    return page;
  }
  async function exportFile(page, source, selector, method, name) {
    const target = path.join(temp, name);
    page.once("dialog", dialog => dialog.accept(target));
    const [response] = await Promise.all([
      page.waitForResponse(r => r.url() === source.base + "/api/" + method),
      page.click(selector)
    ]);
    assert.ok(response.ok(), await response.text());
    assert.equal(fs.readFileSync(target).toString("ascii", 0, 2), "PK");
    const done = page.getByRole("dialog").filter({has:page.locator("#pgOk")});
    await done.getByText(target, {exact:true}).waitFor();
    await done.getByRole("button",{name:"Открыть",exact:true}).waitFor();
    await done.getByRole("button",{name:"Показать в папке"}).waitFor();
    await done.getByRole("button",{name:"Закрыть"}).click();
    await done.waitFor({state:"detached"});
  }
  try {
    assert.ok([2, 5].includes(process.argv.length), "Нужны три пути: полный, проверка, журнал");
    const exe = process.platform === "win32" ? "devserver.exe" : "devserver";
    const seen = new Set();
    for (const [i, name] of editions.entries()) {
      const dir = path.join(temp, name);
      fs.mkdirSync(dir);
      const built = process.argv[2 + i] || path.join("tools/devserver/target", i ? name : "", "release", exe);
      const program = path.join(dir, exe);
      fs.copyFileSync(built, program);
      const binary = fs.readFileSync(program);
      const hash = require("node:crypto").createHash("sha256").update(binary).digest("hex");
      assert.ok(!seen.has(hash), "Для двух вариантов взят один и тот же exe");
      seen.add(hash);
      for (const id of editions) {
        assert.equal(binary.includes("PROVERKA_EDITION=" + id + ";"), id === name, "Встроенная метка: " + name);
      }
      // Не полагаемся только на объявленное имя сборки: в отдельном ядре
      // нет обработчика запроса к модели или сборщика выгрузки журнала.
      assert.equal(binary.includes("/chat/completions"), name !== "journal", "Клиент проверки: " + name);
      assert.equal(binary.includes("Журнал изменился. Обновите предпросмотр перед сохранением."),
        name !== "checking", "Формирование журнала: " + name);
      const ui = i ? path.join(dir, "ui") : path.resolve("ui");
      if (i) {
        execFileSync(process.execPath, ["tools/prepare_edition_ui.js", name, ui], { stdio: "inherit" });
        // Соседний маркер прежнего установщика не должен включить отсутствующий модуль.
        fs.writeFileSync(path.join(dir, "proverka-mode.txt"), name === "checking" ? "journal" : "checking");
      }
      console.log(name, "devserver:", binary.length, "байт", hash);
      targets[name] = { program, ui };
    }

    model.listen(0, "127.0.0.1");
    await once(model, "listening");
    browser = await chromium.launch({ executablePath: process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined });
    for (const name of ["checking", "journal"]) {
      const fresh = await start(name, path.join(temp, name + "-data"));
      // Транспорт devserver файлы не скачивает. Свой EXE доходит до
      // транспорта, чужой отбрасывается ещё до попытки скачивания.
      const own = name === "checking" ? "Proverka-Checking.exe" : "Proverka-Journal.exe";
      for (const asset of ["ProverkaZadaniy.exe", "Proverka-Journal.exe", "Proverka-Checking.exe"]) {
        const url = "https://github.com/ASpezio/Proverka-Zadaniy/releases/download/v99.0.0/" + asset;
        await assert.rejects(fresh.api("update_download", { url, version: "99.0.0" }),
          asset === own ? /скачивание файлов здесь недоступно/i : /другой файл обновления/i);
      }
      const page = await open(fresh, name, true);
      await page.close();
      await fresh.stop();
      console.log(name, "первый запуск и настройки: OK");
    }

    // В полной программе есть и список группы, и оценка, и сохранённая автозапись.
    const original = await start("full");
    const settings = { teacher, onboarded: true, updates: { mode: "manual" }, sound: false, animations: false,
      journal_manual: true, journal_auto: true, active_provider: "test", cache_results: false, concurrency: 1,
      providers: [{ id: "test", kind: "openai", name: "Тест", model: "primary", retries: 0,
        base_url: "http://127.0.0.1:" + model.address().port + "/v1" }] };
    await original.api("set_settings", { settings });
    await original.api("set_app_mode", { app_mode: "full" });
    const params = { group, names: [student] };
    const plan = await original.api("operation_preview", { target: "journal_roster", params });
    await original.api("operation_apply", { target: "journal_roster", params, revision: plan.revision });
    await original.api("journal_set", { group, student, code, grade: 3 });
    assert.equal(await readGrade(original.api), 3);
    await original.stop();
    const journalBefore = saved("journal.json");
    const profileBefore = saved("profile-mode.txt");

    const checking = await start("checking");
    await assert.rejects(checking.api("journal_set", { group, student, code, grade: 2 }));
    await assert.rejects(checking.api("operation_preview", { target: "journal_fill", params: { group, codes: [code], grade: 2 } }));
    await assert.rejects(checking.api("journal_export", { format: "xlsx", path: path.join(temp, "unexpected.xlsx") }));
    const visible = (await checking.api("journal")).groups.find(g => g.name === group);
    assert.ok(visible.roster.includes(student));
    assert.ok(!visible.students.some(s => Object.keys(s.cells || {}).length), "Оценки журнала попали в список проверки");
    const page = await open(checking, "checking");
    fs.writeFileSync(file, "Сумма двух чисел: 10 + 3 = 13.");
    await page.click('[data-view="works"]');
    await page.selectOption("#addGroup", group);
    await page.click("#wRoster");
    await page.locator(".modal-veil.on").getByRole("button", { name: group, exact: true }).click();
    await page.locator('#rgBody [data-f="name"]').first().waitFor();
    assert.equal(await page.inputValue('#rgBody [data-f="name"]'), student);
    await page.click("#drawerClose");
    await page.selectOption("#addAssignment", "__free");
    page.once("dialog", d => d.accept(file));
    await page.click('[data-pick="works"][data-dir="0"]');
    await page.waitForFunction(() => works().length === 1);
    await page.click('[data-view="check"]');
    await page.click("#runBtn");
    await page.waitForFunction(() => !S.run.running && works()[0]?.outcome.status === "done");
    assert.equal(calls, 1);
    const checked = (await checking.api("state")).works[0];
    assert.equal(checked.outcome.final_grade, 5);
    await page.click('[data-view="report"]');
    await page.locator(".report-table .row").waitFor();
    assert.equal(await page.locator("#toJournal:visible").count(), 0);
    await exportFile(page, checking, "#reportGrades", "export", "report.xlsx");
    await checking.api("set_override", { id: checked.id, grade: 4.5 });
    await page.close();
    await checking.stop();
    assert.ok(saved("journal.json").equals(journalBefore), "Проверка изменила оценки журнала");
    const sessionBefore = saved("session.json");
    console.log("Проверка: список группы, приём файла, проверка, ведомость и экспорт без автозаписи: OK");

    const journal = await start("journal");
    const state = await journal.api("state");
    assert.deepEqual(state.works, []);
    assert.deepEqual(state.tasks, []);
    assert.equal(state.settings.providers, undefined);
    await journal.api("set_settings", { settings: { app_edition: "full", app_mode: "full", providers: [], journal_auto: false } });
    assert.equal((await journal.api("state")).settings.app_edition, "journal");
    await assert.rejects(journal.api("start_check"));
    await assert.rejects(journal.api("test_provider"));
    const date = "2024-09-10";
    await journal.api("journal_lesson", { group, date });
    await journal.api("journal_marks", { group, marks: [{ student, date, mark: "+" }] });
    const ledger = await open(journal, "journal");
    for (const selector of ["#jAttestation", "#jImp", '#jMode [data-m="att"]']) await ledger.locator(selector).waitFor();
    await ledger.click(".jt td.cell");
    await ledger.click('#jc [data-g="4"]');
    await ledger.click("#jcSave");
    await ledger.locator("#drawer.on").waitFor({ state: "detached" });
    assert.equal(await readGrade(journal.api), 4);
    // «Итог по выборке»: скрываются заголовок и ячейки, не оценки или расчёты.
    const result = '.jt [data-j-total="selection_result"]';
    const selection = '[data-jh="selection_result"]';
    assert.equal(await ledger.locator(result).count(), 2);
    await ledger.click("#jCols");
    await ledger.uncheck(selection);
    await ledger.click(".modal-veil.on [data-close2]");
    assert.equal(await ledger.locator(result).count(), 0);
    await ledger.reload();
    await ledger.locator(".jt td.cell").waitFor();
    assert.equal(await ledger.locator(result).count(), 0);
    assert.equal(await readGrade(journal.api), 4);
    await ledger.click("#jCols");
    await ledger.check(selection);
    await ledger.click(".modal-veil.on [data-close2]");
    await ledger.locator('.jt th[data-j-total="selection_result"]').filter({ hasText: "Итог по выборке" }).waitFor();
    assert.equal(await ledger.innerText('.jt td[data-j-total="selection_result"]'), "4");
    // У старого профиля был выбран вывод каждого раздела отдельным листом.
    await ledger.evaluate(() => localStorage.setItem("jexpCols", JSON.stringify({
      __layout: "sheets", __parts: ["grades", "twos", "attendance"]
    })));
    await ledger.click('[data-jexp="preview"]');
    await ledger.locator(".jp-grid").filter({ hasText: student }).waitFor();
    assert.equal(await ledger.locator("#jeLayout").count(), 0);
    assert.equal(await ledger.locator("#jpSheet option").count(), 1);
    assert.equal(await ledger.locator(".jp-grid tbody").count(), 3);
    assert.match(await ledger.innerText(".jp-grid"), /С учётом.*«2»/);
    assert.match(await ledger.innerText(".jp-grid"), /Посещаемость/);
    await exportFile(ledger, journal, '[data-save-layout="xlsx"]', "journal_export", "journal.xlsx");
    // В ZIP имена доступны без распаковки в заголовках и в центральном каталоге.
    const book = fs.readFileSync(path.join(temp, "journal.xlsx")).toString("latin1");
    assert.deepEqual([...new Set(book.match(/xl\/worksheets\/sheet\d+\.xml/g))], ["xl/worksheets/sheet1.xml"]);
    await ledger.click('[data-layout="docx"]');
    await ledger.locator(".jp-a4").filter({ hasText: student }).waitFor();
    await exportFile(ledger, journal, '[data-save-layout="docx"]', "journal_export", "journal.docx");
    await ledger.close();
    await journal.stop();
    assert.equal(calls, 1, "Журнал обратился к модели");
    assert.ok(saved("session.json").equals(sessionBefore), "Журнал изменил сессию проверки");
    assert.ok(saved("profile-mode.txt").equals(profileBefore), "Поменялся режим полной программы");
    console.log("Журнал: редактирование, просмотр, Excel и Word без вызова модели: OK");

    const reopened = await start("full");
    const restored = await reopened.api("state");
    assert.equal(restored.settings.teacher, teacher);
    assert.equal(restored.settings.providers[0].model, "primary");
    assert.equal(restored.settings.journal_auto, true);
    assert.equal(restored.works[0].outcome.final_grade, 4.5);
    assert.equal(await readGrade(reopened.api), 4);
    await reopened.stop();
    assert.deepEqual(errors, []);
    console.log("OK: возврат к полному приложению с сохранением обоих наборов данных и настроек.");
  } finally {
    await browser?.close();
    await close();
    model.closeAllConnections();
    model.close();
    fs.rmSync(temp, { recursive: true, force: true });
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
