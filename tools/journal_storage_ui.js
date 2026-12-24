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
    const storage=page.locator("#journalStorage"), status=storage.locator("#journalStorageStatus");
    const toSql=storage.getByRole("button",{name:"Перейти на SQLite",exact:true});
    const dialog=(name)=>page.getByRole("alertdialog",{name,exact:true});
    const migrate=dialog("Перенести журнал в SQLite?"), restore=dialog("Вернуть журнал в JSON?");
    // После закрытия неактивная подложка остаётся в DOM до конца анимации.
    // Дожидаемся её удаления, а не угадываем нужную кнопку по порядку.
    const dismissed=()=>page.locator(".ask-veil").waitFor({state:"detached"});
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: JSON"));
    // Две активации до отрисовки первого кадра: должен появиться лишь один вопрос.
    await toSql.focus();
    await toSql.evaluate(button=>{button.click();button.click();});
    assert.equal(await page.locator(".ask-veil:not([inert])").count(),1,"Повторная активация не должна открывать второй вопрос");
    await migrate.getByRole("button",{name:"Отмена",exact:true}).click();
    await dismissed();
    assert.ok(await toSql.evaluate(button=>button===document.activeElement),"После отмены фокус возвращается на кнопку перехода");
    assert.equal((await api("journal_storage_status")).backend,"json");
    await toSql.click();
    await migrate.getByRole("button",{name:"Перенести журнал",exact:true}).click();
    await dismissed();
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: SQLite"));
    assert.match(await status.innerText(),/Исходная копия/u);
    if(process.env.PV_STORAGE_SHOTS){
      await page.getByText("Формат рабочего журнала",{exact:true}).click();await page.getByText("Формат рабочего журнала",{exact:true}).click();
      await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.startsWith("Текущий формат: SQLite"));
      fs.mkdirSync(process.env.PV_STORAGE_SHOTS,{recursive:true});
      await page.locator("#journalStorage").screenshot({path:path.join(process.env.PV_STORAGE_SHOTS,"journal-storage-sqlite.png"),animations:"disabled"});
    }
    await storage.getByRole("button",{name:"Вернуть в JSON",exact:true}).click();
    if(process.env.PV_STORAGE_SHOTS)await restore.screenshot({path:path.join(process.env.PV_STORAGE_SHOTS,"journal-storage-return.png"),animations:"disabled"});
    await restore.getByRole("button",{name:"Вернуть в JSON",exact:true}).click();
    await dismissed();
    await page.waitForFunction(()=>document.querySelector("#journalStorageStatus")?.textContent.includes("формат: JSON"));
    assert.ok(Array.isArray(JSON.parse(fs.readFileSync(path.join(dir,"journal.json"),"utf8")).entries));assert.deepEqual(errors,[]);
    console.log("OK: Настройки → отмена → SQLite → подтверждённый возврат в JSON; ошибок браузера нет.");
  }finally{await browser?.close();await close();fs.rmSync(dir,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
