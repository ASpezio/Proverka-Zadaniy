// node tools/journal_storage_editions.js PATH_TO_FULL PATH_TO_CHECKING_ONLY PATH_TO_JOURNAL_ONLY
// Из корня репозитория после сборки редакций в release.yml (Node 20+):
// PV_UI_DIR="$PWD/ui" node tools/journal_storage_editions.js tools/devserver/target/release/devserver tools/devserver/target/checking/release/devserver tools/devserver/target/journal/release/devserver
// Дополнительные переменные не нужны; на Windows передайте три пути к devserver.exe.
// Три разных бинарника открывают один вымышленный профиль по очереди. Без сети, кроме loopback.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

(async () => {
  const binaries = process.argv.slice(2).map(p => path.resolve(p));
  assert.equal(binaries.length, 3, "Укажите devserver полной версии, проверки и журнала");
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-editions-sqlite-"));
  const { server, close } = require("./audit_smoke_server")();
  try {
    const data = path.join(temp, "profile");
    const file = path.join(data, "journal.json");
    fs.mkdirSync(data);
    const group = "Учебная группа", student = "Студент 01", second = "Студент 02";
    const original = {
      entries: [{ group, student, code: "ПР 1", grade: 4, comment: "HIDDEN-GRADE", extra: "HIDDEN-ENTRY-EXTENSION" }],
      groups: [{ name: group }], rosters: { [group]: [student] },
      attendance: { [group]: { [student]: { "2026-01-01": "HIDDEN-ATTENDANCE" } } },
      extension: { report: "HIDDEN-FUTURE" },
    };
    fs.writeFileSync(file, JSON.stringify(original));
    const full = await server(data, binaries[0]);
    assert.equal((await full.api("journal_storage_switch", { target: "sqlite", confirmed: true })).backend, "sqlite");
    await full.stop();
    const marker = fs.readFileSync(file);
    const checking = await server(data, binaries[1]);
    assert.equal((await checking.api("state")).settings.app_mode, "checking");
    const payload = { target: "journal_roster", params: { group, names: [student, second] } };
    const plan = await checking.api("operation_preview", payload);
    assert.ok(!JSON.stringify(plan).includes("HIDDEN-"));
    const updated = await checking.api("operation_apply", { ...payload, revision: plan.revision });
    assert.ok(!JSON.stringify(updated).includes("HIDDEN-"));
    await assert.rejects(checking.api("backup_now"));
    await assert.rejects(checking.api("journal_set", { group, student, code: "ПР 1", grade: 2 }));
    await assert.rejects(checking.api("journal_storage_switch", { target: "json", confirmed: true }));
    assert.deepEqual(fs.readFileSync(file), marker);
    await checking.stop();
    const journal = await server(data, binaries[2]);
    assert.equal((await journal.api("state")).settings.app_mode, "journal");
    await journal.api("backup_now");
    assert.equal((await journal.api("journal_storage_switch", { target: "json", confirmed: true })).backend, "json");
    const result = JSON.parse(fs.readFileSync(file, "utf8"));
    for (const key of ["entries", "attendance", "extension"]) assert.deepEqual(result[key], original[key]);
    assert.deepEqual(result.rosters[group], [student, second]);
    console.log("OK: full → checking-only (только состав) → journal-only → обратный JSON, без изменения оценок, посещаемости и полей других версий.");
  } finally { await close(); fs.rmSync(temp, { recursive: true, force: true }); }
})().catch(err => { console.error(err); process.exitCode = 1; });
