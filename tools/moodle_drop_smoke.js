"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

module.exports = async function moodleDropSmoke(browser, base) {
  const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  page.setDefaultTimeout(9500);
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), "pv-moodle-drop-"));
  const group = "Moodle " + path.basename(folder);
  const archive = path.join(folder, "Ответы Moodle.ZIP");
  const invalid = path.join(folder, "Не из Moodle.zip");
  try {
    execFileSync(process.env.PV_PYTHON || (process.platform === "win32" ? "python" : "python3"), ["-c", `
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], 'w', compression=zipfile.ZIP_DEFLATED) as archive:
    archive.writestr('Иванов Семён_771_assignsubmission_file_решение.txt', 'Первый ответ. Значение равно четырём.')
    archive.writestr('Кукушкина Анна_772_assignsubmission_file/решение.txt', 'Второй ответ. Другой исходный материал.')
    archive.writestr('Кукушкина Анна_772_assignsubmission_file/обоснование.md', 'Дополнительная часть решения.')
with zipfile.ZipFile(sys.argv[2], 'w') as archive:
    archive.writestr('перечень.txt', 'Это обычный архив, не выгрузка ответов Moodle.')
`, archive, invalid]);
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    await page.evaluate(async group => {
      S.state = await api("group_save", {name: group, program: ""});
      S.state = await api("state");
      S.addGroup = group;
      S.workSemester = "II";
    }, group);
    await page.click('[data-view="works"]');
    await page.selectOption("#addAssignment", "__free");
    // Браузер не предоставляет абсолютные пути при системном перетаскивании:
    // подаём событие именно в зарегистрированный обработчик Tauri, API настоящее.
    const drop = (...paths) => page.evaluate(paths =>
      handleFileDragDrop({payload:{type:"drop", paths}}), paths);
    const apply = async () => {
      const response = page.waitForResponse(r => r.url().endsWith("/api/operation_apply")
        && r.request().postDataJSON().target === "moodle_import");
      await page.click("#mdZip");
      await page.locator('.ask-veil.on [data-a="1"]').click();
      return response;
    };
    await drop(archive, invalid);
    assert.match(await page.locator("#toasts").innerText(), /Перетащите архив Moodle отдельно/);
    await drop(invalid);
    await page.locator("#mdDropped").waitFor();
    assert.equal(await page.inputValue("#mdGroup"), group);
    assert.equal(await page.inputValue("#mdSemester"), "II");
    assert.equal(await page.inputValue("#mdAssignment"), "__free");
    assert.equal((await apply()).status(), 400);
    await page.waitForFunction(() => /не найдено ответов Moodle/.test($("#mdOut").textContent));
    assert.ok(await page.locator("#mdZip").isEnabled());
    await drop(archive);
    assert.match(await page.locator("#mdDropped").innerText(), /Ответы Moodle\.ZIP/);
    assert.equal(await page.evaluate(async group => (await api("state")).works.filter(w => w.group === group).length, group), 0);
    const response = await apply();
    const json = await response.json();
    assert.ok(response.ok(), json.error);
    assert.equal(json.moodle.students, 2);
    assert.equal(json.moodle.extra, 1);
    await page.waitForFunction(() => S.batch?.ids.size === 2);
    const works = await page.evaluate(group => S.state.works.filter(w => w.group === group), group);
    assert.deepEqual(works.map(w => w.student).sort(), ["Иванов Семён", "Кукушкина Анна"]);
    assert.ok(works.every(w => w.semester === "II" && w.free_check));
    await drop(archive);
    assert.equal((await apply()).status(), 400);
    await page.waitForFunction(() => /уже загружены/.test($("#mdOut").textContent));
    assert.equal(await page.evaluate(async group => (await api("state")).works.filter(w => w.group === group).length, group), 2);
    assert.deepEqual(errors, []);
    console.log("Moodle ZIP drop: preserved group/semester, imported two students and an attachment, rejected invalid and duplicate archives");
  } finally {
    await page.close();
    fs.rmSync(folder, {recursive:true, force:true});
  }
};
