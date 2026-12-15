// Из корня: node tools/assignment_scope_smoke.js (после сборки devserver).
// Только временный профиль, локальные файлы и ручные оценки. Никаких запросов к модели.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { chromium } = require("playwright");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-assignment-"));
  const { server, close } = require("./audit_smoke_server")();
  let browser;
  try {
    const { api, base } = await server(path.join(temp, "profile"));
    const file = (name, body) => {
      const dest = path.join(temp, name + ".txt");
      fs.writeFileSync(dest, body);
      return dest;
    };
    const previous = "Проба-А", current = "Проба-Б";
    await api("set_settings", { settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false} });
    for (const name of [previous, current]) await api("group_save", {name, program:""});
    const tasks = await api("add_paths", {kind:"tasks",paths:[
      file("ПР1", "Вариант 1\nРассчитайте периметр."), file("ПР2", "Вариант 1\nРешите уравнение.")
    ]});
    const [first, second] = ["ПР1","ПР2"].map(code => tasks.sets.find(s => s.code === code).id);
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(base);
    const go = view => page.click('[data-view="' + view + '"]');
    const confirm = yes => page.click('.ask-veil.on [data-a="' + Number(yes) + '"]');
    const add = async (group, code, name) => {
      await go("works");
      await page.selectOption("#addGroup", group);
      await page.selectOption("#addAssignment", code);
      const input = file(name, "Решение: " + name);
      page.once("dialog", dialog => dialog.accept(input));
      await page.click('[data-pick="works"][data-dir="0"]');
      await page.waitForFunction(path => works().some(w => w.path === path && S.batch?.ids.has(w.id)), input);
      return (await api("state")).works.find(w => w.path === input).id;
    };
    const grade = async (id, value) => {
      await page.click('tr.row[data-id="' + id + '"] .item-title');
      await page.click('#ovr [data-g="' + value + '"]');
      await page.fill("#ovrComment", "Ответ проверен по первому заданию");
      await page.click("#ovrSave");
      await page.waitForSelector("#drawer.on", {state:"detached"});
    };
    const get = async id => (await api("state")).works.find(w => w.id === id);
    const a = await add(previous, first, "ПР1 Алексеева Ева");
    await grade(a, 5);
    const b = await add(current, second, "ПР2 Кедров Тихон");
    await grade(b, 4);
    await go("check");
    assert.equal(await page.locator('.q-item[data-id="' + b + '"]').count(), 1);
    await page.selectOption("#runGroup", previous);
    assert.ok(await page.isEnabled("#runBtn"));
    assert.deepEqual(await page.locator(".q-item").evaluateAll(items => items.map(el => el.dataset.id)), [a]);
    await go("works");
    const assignment = page.locator('[data-code-w="' + a + '"]');
    await assignment.selectOption(second);
    await confirm(false);
    await page.waitForFunction(id => document.querySelector('[data-code-w="'+id+'"]').value === "ПР1", a);
    assert.equal((await get(a)).outcome.final_grade, 5);
    await page.check("#selAll");
    await page.selectOption("#bulkSet", second);
    await page.click("#bulkApply");
    assert.match(await page.innerText(".ask-veil.on .modal-body"), /заново: 1\./);
    await confirm(true);
    await page.locator('tr.row[data-id="' + a + '"] .revision-badge').waitFor();
    const changed = await get(a);
    assert.equal(changed.assignment_id, second);
    assert.equal(changed.outcome.final_grade, null);
    assert.equal(changed.outcome.override_comment, "");
    assert.deepEqual(changed.prior_grades, [5]);
    assert.equal((await get(b)).outcome.final_grade, 4);
    assert.equal((await api("journal_add", {only_group:previous})).added, 0);
    await assignment.selectOption("__free");
    const note = page.locator('[data-free-note="' + a + '"]');
    await note.waitFor();
    await grade(a, 3);
    await note.fill("Уделите внимание единицам измерения");
    await note.press("Tab");
    await confirm(true);
    await page.locator('tr.row[data-id="' + a + '"] .revision-badge').waitFor();
    assert.deepEqual((await get(a)).prior_grades, [5,3]);
    await page.click("#clearWorks");
    await confirm(true);
    await page.waitForFunction(() => !works().length);
    await go("check");
    assert.ok(await page.isDisabled("#runBtn"));
    assert.doesNotMatch(await page.innerText("#runBtnWrap"), /Последняя партия/);
    assert.deepEqual(errors, []);
    console.log("OK: смена ПР и пожелания, отмена, перенос только старой оценки в историю, выбор другой группы и очистка партии.");
  } finally {
    await browser?.close();
    await close();
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(e => { console.error(e); process.exitCode = 1; });
