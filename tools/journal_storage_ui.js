// Проверяет именно переключатели в настройках, а не только внутренние команды.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { chromium } = require("playwright");
(async()=>{
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-sql-ui-")), {server,close}=require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base}=await server(dir);
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},animations:false}});
    browser=await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page=await browser.newPage({viewport:{width:1250,height:880},reducedMotion:"reduce"}), errors=[];
    page.on("pageerror", e=>errors.push(String(e)));
    await page.goto(base);await page.locator("#setBtn").click();await page.getByText("Формат рабочего журнала",{exact:true}).click();
    const status=page.locator("#journalStorageStatus");
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: JSON"));
    await page.getByRole("button",{name:"Перейти на SQLite"}).click();
    await page.getByRole("button",{name:"Отмена",exact:true}).last().click();assert.equal((await api("journal_storage_status")).backend,"json");
    await page.getByRole("button",{name:"Перейти на SQLite"}).click();await page.getByRole("alertdialog").getByRole("button",{name:"Перенести журнал",exact:true}).click();
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: SQLite"));
    assert.match(await status.innerText(),/Исходная копия/u);
    if(process.env.PV_STORAGE_SHOTS){
      await page.getByText("Формат рабочего журнала",{exact:true}).click();await page.getByText("Формат рабочего журнала",{exact:true}).click();
      await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.startsWith("Текущий формат: SQLite"));
      fs.mkdirSync(process.env.PV_STORAGE_SHOTS,{recursive:true});
      await page.locator("#journalStorage").screenshot({path:path.join(process.env.PV_STORAGE_SHOTS,"journal-storage-sqlite.png"),animations:"disabled"});
    }
    await page.getByRole("button",{name:"Вернуть в JSON",exact:true}).click();
    if(process.env.PV_STORAGE_SHOTS)await page.getByRole("alertdialog").screenshot({path:path.join(process.env.PV_STORAGE_SHOTS,"journal-storage-return.png"),animations:"disabled"});
    await page.getByRole("alertdialog").getByRole("button",{name:"Вернуть в JSON",exact:true}).click();
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: JSON"));
    assert.ok(Array.isArray(JSON.parse(fs.readFileSync(path.join(dir,"journal.json"),"utf8")).entries));assert.deepEqual(errors,[]);
    console.log("OK: Настройки → отмена → SQLite → подтверждённый возврат в JSON; ошибок браузера нет.");
  }finally{await browser?.close();await close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
