// Запускать с локальным devserver на отдельном тестовом профиле.
// Настоящие импорт, ведомость и журнал. Вызов модели заменён перехватом запроса.
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const assert = require("node:assert/strict");

module.exports = async function submissionSmoke(browser, base) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  page.setDefaultTimeout(9500);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "pv-batch-"));
  const group = "Тест-" + path.basename(folder);
  const names = ["Кедров Тихон", "Перламутрова Яна"];
  function file(name) {
    const dest = path.join(folder, name + ".txt");
    fs.writeFileSync(dest, "Пример из учебника: Перламутрова Яна. Решение " + name);
    return dest;
  }
  async function pick(files) {
    page.once("dialog", dialog => dialog.accept(files.join(";")));
    await page.click('[data-pick="works"][data-dir="0"]');
    await page.waitForSelector("#batchApply");
  }
  try {
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    await page.evaluate(async ({names,group,old}) => {
      const params = {group,names};
      const plan = await api("operation_preview", {target:"journal_roster",params});
      await api("operation_apply", {target:"journal_roster",params,revision:plan.revision});
      for (const [i,semester] of ["I","II"].entries()) {
        const added = await api("add_paths", {group,semester,paths:[old[i]],kind:"works",free_check:true});
        await api("set_override", {id:added.added_ids[0],grade:5});
      }
      S.state = await api("state");
      S.addGroup = group;
      S.workSemester = "I";
      S.checkSet = S.filters.rSet = "__semester:I";
      S.jFilter = {semester:"I", subject:"Старый предмет"};
    }, {names,group,old:[file("Старая А"),file("Старая Б")]});
    await page.click('[data-view="works"]');
    await page.selectOption("#addAssignment", "__free");
    await pick([file("Кедров первая"),file("Кедров вторая")]);
    for (const row of await page.locator("#batchFiles tr").all()) {
      assert.equal(await row.locator('[data-b="student"]').inputValue(), names[0]);
      assert.equal(await row.locator('[data-b="partner"]').inputValue(), "");
      await row.locator('[data-b="semester"]').selectOption("II");
    }
    await page.locator('[data-b="partner"]').first().selectOption(names[1]);
    await page.click("#batchApply");
    await page.waitForFunction(() => S.batch?.ids.size === 2);
    const ids = await page.evaluate(() => [...S.batch.ids].sort());
    assert.deepEqual(await page.evaluate(() => S.jFilter), {semester:"II",subject:""});
    assert.equal(await page.inputValue("#addWorkSemester"), "II");
    // Не посылаем результаты учебных работ даже на локальную модель.
    await page.route("**/api/check_privacy", route => route.fulfill({json:{
      routes:[{place:"device",model:"fixture"}],files:[],proof:"test-plan",confirm:false
    }}));
    await page.route("**/api/start_check", route => route.fulfill({status:400,json:{error:"Тест: запуск перехвачен"}}));
    await page.click('[data-view="check"]');
    await page.locator('#runBtnWrap [data-proof="test-plan"]').waitFor();
    const launch = page.waitForRequest("**/api/start_check");
    await page.click("#runBtn");
    assert.deepEqual((await launch).postDataJSON().ids.sort(), ids);
    await page.evaluate(async ids => {
      for (const [i,id] of ids.entries()) await api("set_override", {id,grade:3+i});
      S.state = await api("state");
    }, ids);
    await page.click('[data-view="report"]');
    // Первый ответ журнала заново рисует шапку и тело ведомости.
    // Дожидаемся списка групп, чтобы не прочитать строки между двумя отрисовками.
    await page.waitForFunction(() => Array.isArray(S.repGroups));
    await page.locator("[data-rep-check]").first().waitFor();
    assert.deepEqual(await page.locator("[data-rep-check]").evaluateAll(
      list => list.map(el => el.dataset.repCheck).sort()), ids);
    const packet = await page.evaluate(ids => api("feedback_packet",{ids}), ids);
    assert.deepEqual(packet.recipients.map(r => [r.name, r.works.length]), [[names[0],2],[names[1],1]]);
    await page.click("#toJournal");
    const modal = page.locator('.modal-veil.on:has([data-v="new"])');
    assert.match(await modal.innerText(), /Было: [34].*Новая оценка: [34]/s);
    await modal.locator('[data-v=""]').click();
    const read = () => page.evaluate(async group => (await api("journal")).groups.find(g => g.name === group), group);
    assert.equal((await read()).codes.length, 0);
    await page.click("#toJournal");
    const saved = page.waitForResponse(r => r.url().endsWith("/api/journal_add")
      && Object.keys(r.request().postDataJSON().choices).length === 1);
    await modal.locator('[data-v="new"]').click();
    assert.equal((await (await saved).json()).added, 3);
    const view = await read();
    assert.equal(view.codes.length, 2);
    assert.deepEqual(view.students.map(s => Object.keys(s.cells).length), [2,1]);
    await page.click('[data-view="journal"]');
    await page.locator("#jfSem").waitFor();
    assert.equal(await page.inputValue("#jfSem"), "II");
    await page.click('[data-view="works"]');
    await pick([file("Кедров третья"),file("Кедров четвёртая")]);
    await page.locator('[data-b="semester"]').first().selectOption("I");
    await page.click("#batchApply");
    await page.waitForFunction(() => S.batch?.label.includes("I (1)") && S.batch.label.includes("II (1)"));
    assert.deepEqual(await page.evaluate(() => [S.jFilter.semester,works().filter(inCheckScope).length]), ["",2]);
    assert.deepEqual(errors,[]);
  } finally {
    await page.evaluate(group => api("group_delete", {name:group,works:true,entries:true}), group).catch(() => {});
    await page.close();
    fs.rmSync(folder,{recursive:true,force:true});
  }
};
