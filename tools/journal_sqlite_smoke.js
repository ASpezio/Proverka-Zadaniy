// Run with the normal devserver or a journal-only binary. No external service.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { chromium } = require("playwright");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-jr-sql-"));
  const {server, close} = require("./audit_smoke_server")();
  let browser;
  try {
    const data = path.join(temp,"profile");
    const {base, api} = await server(data);
    const group="ТЕСТ", student="Пробников Макар", code="ПР 1";
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},sound:false,animations:false}});
    const params={group,names:[student]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    const set = grade => api("journal_set",{group,student,code,grade,comment:"Синтетический пример"});
    const grade = async client => {
      const row=(await client("journal")).groups.find(g=>g.name===group).students.find(s=>s.name===student);
      return Object.values(row.cells).find(c=>c.grade)?.grade;
    };
    await set(4);
    const name=(await api("backup_now")).list[0].name;
    await set(5);
    let unchanged=fs.readFileSync(path.join(data,"journal.json"));
    await assert.rejects(api("journal_sqlite_rehearsal"),/явная команда/u);
    browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:880},reducedMotion:"reduce"});
    const errors=[];
    page.on("pageerror",e=>errors.push(String(e)));
    await page.goto(base);
    await page.locator("#setBtn").click();
    await page.getByText("Проверить совместимость журнала с SQLite",{exact:true}).click();
    await page.getByRole("button",{name:"Проверить копию журнала"}).click();
    await page.waitForFunction(()=>/Временная база удалена|Проверка не завершена/u.test(document.querySelector("#bkSqliteResult")?.textContent || ""));
    assert.match(await page.locator("#bkSqliteResult").innerText(),/Временная база удалена/u);
    assert.deepEqual(fs.readFileSync(path.join(data,"journal.json")),unchanged);
    assert.deepEqual(errors,[]);
    await api("backup_restore",{name});
    assert.equal(await grade(api),4);
    await api("undo");
    assert.equal(await grade(api),5);
    const pack=path.join(temp,"journal.proverka");
    const parts={settings:false,curriculum:false,session:false,journal:true,results:false,looks:false,files:false};
    await api("export_all",{path:pack,parts});
    const clean=await server(path.join(temp,"imported"));
    await clean.api("import_all",{path:pack,parts});
    assert.equal(await grade(clean.api),5);
    // Настоящие кнопки: отмена не создаёт БД, подтверждение переключает источник,
    // обратный переход берёт новую оценку из базы, а не сохранённый перед миграцией JSON.
    await page.locator("#journalStorage summary").click();
    const status=page.locator("#journalStorageStatus");
    await page.getByText(/Текущий формат: JSON/).waitFor();
    await page.locator("#journalToSql").click();
    await page.locator('.ask-veil.on [data-a="0"]').click();
    assert.equal((await api("journal_storage_status")).backend,"json");
    assert.equal(fs.existsSync(path.join(data,"journal-storage.sqlite3")),false);
    const change=async button=>{
      await page.locator(button).click();
      await page.locator('.ask-veil.on [data-a="1"]').click();
    };
    await change("#journalToSql");
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("Текущий формат: SQLite."));
    assert.ok(await page.locator("#journalToSql").isDisabled());
    await set(3);
    await change("#journalToJson");
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("Текущий формат: JSON."));
    assert.ok((await status.innerText()).includes("сверены"));
    assert.equal(await grade(api),3);
    const current=JSON.parse(fs.readFileSync(path.join(data,"journal.json"),"utf8"));
    assert.equal(current.entries.find(row=>row.student===student).grade,3);
    // App-level encrypted profile: completed rehearsal never replaces/reseals original.
    await api("vault_enable");
    unchanged=fs.readFileSync(path.join(data,"journal.json"));
    assert.equal(unchanged.includes(Buffer.from(student)),false);
    const result=await api("journal_sqlite_rehearsal",{confirmed:true});
    assert.equal(result.entries,1);
    assert.ok(result.rollback && result.backup && result.identical && result.mode==="wal");
    assert.deepEqual(fs.readFileSync(path.join(data,"journal.json")),unchanged);
    await page.locator("#journalStorage summary").click();
    await page.locator("#journalStorage summary").click();
    await page.getByText(/Шифрование профиля сохранено/).waitFor();
    assert.ok(await page.locator("#journalToSql").isDisabled());
    assert.deepEqual(errors,[]);
    console.log("OK: settings → rehearsal, actual JSON/SQLite migration buttons, cancel/reverse/current grade, backups/undo/transfer and encrypted-profile guard.");
  } finally { await browser?.close(); await close(); fs.rmSync(temp,{recursive:true,force:true}); }
})().catch(err=>{console.error(err);process.exitCode=1;});
