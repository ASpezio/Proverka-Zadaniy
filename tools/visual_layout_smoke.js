// Геометрия на реальных экранах, с работой из файла. Отдельная сессия,
// чтобы смена стиля, оценки и группы не попадала в остальные сценарии.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

module.exports = async function visualLayout(browser, _base, shots) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pv-layout-"));
  const { server, close } = require("./audit_smoke_server")();
  const page = await browser.newPage({ viewport: { width: 1040, height: 680 }, reducedMotion: "reduce", deviceScaleFactor: 1.5 });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));

  async function show(view, ready) {
    await page.click('[data-view="' + view + '"]');
    await page.locator(ready).first().waitFor();
    await page.evaluate(() => document.fonts.ready);
    await page.locator("#view").evaluate(el => {
      if (el.scrollWidth > el.clientWidth + 1) throw Error("Шаг шире окна: " + el.querySelector("h1").textContent);
    });
  }

  async function checkTable(target) {
    await page.locator(target).first().evaluate(last => {
      const area = last.closest(".table-scroll"), pane = last.closest("#view, #drawerBody");
      if (!area || pane.scrollWidth > pane.clientWidth + 1) throw Error("Таблица сдвигает весь экран");
      area.scrollLeft = area.scrollWidth;
      const r = last.getBoundingClientRect(), a = area.getBoundingClientRect();
      if (r.right > a.right + 1 || r.left < a.left - 1) throw Error("Последний столбец недоступен");
      area.scrollLeft = 0;
    });
  }

  try {
    const { base, api } = await server(path.join(dir, "data"));
    const group = "ИС-99", student = "Лесовикова Марфа";
    const file = path.join(dir, student + " ПР1_практическая_работа_по_информационным_технологиям.txt");
    fs.writeFileSync(file, "Учебная работа");
    await api("set_settings", { settings: { onboarded: true, updates: { mode: "manual" },
      font_size: 18, look_style: "brutal", sound: false, animations: false, half_grades: true } });
    await api("journal_roster", { group, names: [student] });
    await api("journal_topic", { group, code: "ПР1", action: "set", topic: { kind: "work", title: "Работа с таблицами" } });
    await api("journal_set", { group, student, code: "ПР1", grade: 4.5 });
    const added = await api("add_paths", { kind: "works", paths: [file], group, free_check: true });
    await api("set_override", { id: added.added_ids[0], grade: 4 });
    await page.goto(base);
    await page.locator('#app[data-style="brutal"] .page-head').waitFor();
    await page.setViewportSize({ width: 800, height: 480 });
    await page.locator("#app > .rail").evaluate(el => {
      el.scrollTop = el.scrollHeight;
      const r = el.querySelector("#setBtn").getBoundingClientRect();
      if (r.top < 0 || r.bottom > innerHeight || el.getBoundingClientRect().bottom > innerHeight)
        throw Error("Низ боковой панели недоступен");
    });
    await page.click("#setBtn");
    await page.locator("#drawer.on #sMws").waitFor();
    await page.click("#drawerClose");
    await show("model", "#testProv");
    await page.locator("#testProv").evaluate(el => {
      const card = el.closest(".card");
      if (card.scrollWidth > card.clientWidth + 1 || card.querySelector('[data-f="model"]').clientWidth < 160)
        throw Error("Не помещаются поле модели и проверка связи");
    });
    if (shots) {
      await page.locator("#testProv").scrollIntoViewIfNeeded();
      await page.screenshot({path: path.join(shots, "layout-provider.png")});
    }
    await page.click("#lookBtn");
    await page.click('[data-st="liquid"]');
    await page.click("#lkClose");
    await show("works", "#selAll");
    await checkTable("[data-del-w]");
    await page.locator("tr.row .item-title").first().click();
    const half = page.locator('#ovr [data-g="4.5"]');
    await half.scrollIntoViewIfNeeded();
    await half.evaluate(el => {
      const range = document.createRange();
      range.selectNodeContents(el);
      if (range.getClientRects().length !== 1 || el.scrollHeight > el.clientHeight + 1)
        throw Error("Дробная оценка перенесена на вторую строку");
    });
    if (shots) await page.screenshot({path: path.join(shots, "layout-grades.png")});
    await page.click("#drawerClose");
    await show("report", "#repAll");
    await checkTable(".report-table .comment");
    await show("journal", "#jTopics");
    await page.click("#jTopics");
    await page.locator("#drawer.on #tpAll").waitFor();
    await checkTable("[data-tedit]");
    assert.ok(await page.locator("[data-tsel]").first().evaluate(el => el.offsetWidth < 30));
    await page.click("#drawerClose");
    await page.setViewportSize({ width: 1181, height: 720 });
    await show("check", "#saveCrit");
    await page.locator("#saveCrit, #resetCrit").evaluateAll(buttons => {
      if (buttons.length !== 2 || buttons.some(el => el.scrollWidth > el.clientWidth + 1))
        throw Error("Обрезаны подписи кнопок критериев");
    });
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
    await close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
};
