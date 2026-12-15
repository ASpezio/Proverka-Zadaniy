// Изолированный devserver: реальные файлы, сессия, API и переходы по экрану.
// Путь к бинарнику можно задать через PROVERKA_TEST_SERVER.
const assert = require("node:assert/strict");
const {spawn} = require("node:child_process");
const {once} = require("node:events");
const path = require("node:path");
const fs = require("node:fs");
const os = require("node:os");
const net = require("node:net");

module.exports = async function reviewFilters(browser) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "review-smoke-"));
  const page = await browser.newPage({viewport: {width: 1180, height: 740}, reducedMotion: "reduce"});
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(8000);
  const click = sel => page.locator(sel).click();
  const ready = sel => page.locator(sel).waitFor();
  const view = name => click(`[data-view="${name}"]`);
  const pill = key => click(`[data-filter-tag="${key}"]`);
  const save = async name => {
    await click("[data-rv-save]");
    await page.fill("#atIn", name);
    await click("#atOk");
    await page.locator("[data-rv-apply]").filter({hasText:name}).waitFor();
  };
  let child;
  try {
    const reservation = net.createServer();
    reservation.listen(0, "127.0.0.1");
    await once(reservation, "listening");
    const port = reservation.address().port;
    await new Promise(resolve => reservation.close(resolve));
    const target = process.env.CARGO_TARGET_DIR || path.join(__dirname, "devserver", "target");
    const bin = process.env.PROVERKA_TEST_SERVER || path.join(target, "release", process.platform === "win32" ? "devserver.exe" : "devserver");
    child = spawn(bin, ["serve", String(port), path.resolve(__dirname, "../ui")],
      {env:{...process.env, PROVERKA_DATA:path.join(root, "data")}, stdio:["ignore", "ignore", "pipe"]});
    await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("exit", code => reject(Error("Не удалось запустить стенд меток: " + code)));
      child.stderr.on("data", chunk => { if (String(chunk).includes("devserver:")) resolve(); });
    });
    const files = ["Группа А/Весна", "Группа А/Осень", "Группа Б/Весна"].map(name => {
      const file = path.join(root, name + ".txt");
      fs.mkdirSync(path.dirname(file), {recursive:true});
      fs.writeFileSync(file, "Пример учебной работы " + name);
      return file;
    });
    await page.route("**/api/list_models", r => r.fulfill({json:{models:[]}}));
    await page.goto("http://127.0.0.1:" + port);
    await view("works");
    await page.selectOption("#addGroup", "__folder");
    await page.selectOption("#addAssignment", "__free");
    page.once("dialog", dialog => dialog.accept(files.join(";")));
    await click('[data-pick="works"][data-dir="0"]');
    // Массовая загрузка теперь подтверждает автора каждой работы до сохранения.
    await ready("#batchApply");
    const authors=await page.locator('#batchFiles [data-b="student"]').all();
    assert.equal(authors.length,3);
    for (const [i,f] of authors.entries()) await f.fill(["Иванов Иван","Петров Пётр","Сидорова Анна"][i]);
    await click("#batchApply");
    await ready("#view tr.row:nth-child(3)");
    const row = page.locator("#view tr.row").filter({hasText:"Группа А"}).filter({hasText:"Весна.txt"});
    await row.locator(".item-title").click();
    await page.fill("#ovrComment", "Пока не сохранено");
    for (const key of ["retake", "manual", "clarify"]) {
      const sel = `[data-mark-work="${key}"]`;
      await click(sel);
      await ready(sel + '[aria-pressed="true"]');
    }
    assert.equal(await page.inputValue("#ovrComment"), "Пока не сохранено");
    await click("#drawerClose");
    await page.selectOption("#wg", "Группа А");
    await click('[data-ws="new"]');
    await page.fill("#wq", "Весна");
    await page.waitForFunction(() => document.querySelectorAll("#view tr.row").length === 1);
    await pill("manual"); await pill("clarify");
    await save("Весна <пара> & группа");
    await click("[data-rv-reset]");
    assert.equal(await page.locator("#view tr.row").count(), 3);
    await view("check");
    await page.selectOption("#qfGroup", "Группа А");
    await click('[data-qst="pending"]');
    await page.fill("#qfQ", "Весна");
    await pill("retake");
    await save("Нужно пересдать");
    await view("report");
    await ready("#repAll");
    await click('[data-f="none"]');
    await pill("manual");
    await save("Без оценки");
    await page.reload();
    await view("works");
    await click("[data-rv-apply]");
    assert.equal(await page.inputValue("#wg"), "Группа А");
    assert.equal(await page.inputValue("#wq"), "Весна");
    assert.equal(await row.locator(".rv-badges .chip").count(), 3);
    assert.equal(await page.locator('[data-filter-tag][aria-pressed="true"]').count(), 2);
    await click("#filterWorks");
    await page.locator("#rmPreview").filter({hasText:"Выбрано работ — 1."}).waitFor();
    await page.keyboard.press("Escape");
    await view("check");
    await click("[data-rv-apply]");
    assert.equal(await page.inputValue("#qfQ"), "Весна");
    assert.equal(await page.inputValue("#qfGroup"), "Группа А");
    assert.equal(await page.locator(".q-item").count(), 1);
    await ready('[data-qst="pending"].on');
    await page.reload();
    await view("report");
    await click("[data-rv-apply]");
    await ready('[data-f="none"].on');
    assert.equal(await page.locator(".report-table tr.row").count(), 1);
    await click(".report-table .item-title");
    await click('[data-mark-work="manual"]');
    await ready('[data-mark-work="manual"][aria-pressed="false"]');
    await click("#drawerClose");
    await ready("#repAll");
    assert.equal(await page.locator(".report-table tr.row").count(), 0);
    await click("[data-rv-del]");
    await click('.ask-veil [data-a="1"]');
    await page.locator("[data-rv-apply]").waitFor({state:"detached"});
    await view("works");
    await ready("[data-rv-apply]");
    await page.evaluate(async () => { await saveSettings({blind_review:true}); });
    await page.reload();
    await view("works");
    await ready("[data-filter-tag=manual]");
    assert.equal(await page.locator("[data-rv-save], [data-rv-apply]").count(), 0);
    assert.ok(!await page.locator("#view").evaluate(el => el.textContent.includes("Весна <пара>")));
    assert.deepEqual(errors, []);
  } finally {
    await page.close();
    if (child?.pid && child.exitCode == null) { child.kill(); await once(child, "exit"); }
    fs.rmSync(root, {recursive:true, force:true});
  }
};
