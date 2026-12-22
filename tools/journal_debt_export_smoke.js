// Проверяет именно действия преподавателя и запоминание выбора; данные вымышленные.
const {chromium} = require("playwright");
const assert = require("node:assert/strict"), fs = require("node:fs"), os = require("node:os"), path = require("node:path");
(async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pv-debt-ui-")), servers = require("./audit_smoke_server")();
  let browser;
  try {
    const {api,base} = await servers.server(dir), group = "Группа", student = "Пример А";
    await api("set_settings",{settings:{onboarded:true,animations:false,updates:{mode:"manual"}}});
    const params = {group,names:[student]};
    const plan = await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    for (const [code,grade] of [["Сдано",2],["Возврат",0]]) {
      await api("journal_topic",{group,code,topic:{kind:"work"}});
      await api("journal_set",{group,student,code,grade});
    }
    browser = await chromium.launch();
    const page = await browser.newPage({viewport:{width:1250,height:850},reducedMotion:"reduce"}), errors = [];
    page.setDefaultTimeout(7500);
    page.on("pageerror", e => errors.push(e.message));
    await page.goto(base);
    await page.locator('[data-view="journal"]').click();
    for (const [index,ext] of ["docx","xlsx"].entries()) {
      await page.locator("#jDebt").click();
      const dlg = page.getByRole("dialog",{name:"Выгрузка долгов"});
      await dlg.getByText("Возврат",{exact:true}).waitFor();
      const skip = dlg.getByRole("checkbox",{name:/Не включать сданные/});
      assert.equal(await skip.isChecked(),index !== 0);
      if (index === 0) {
        await dlg.getByText("Сдано («2»)",{exact:true}).waitFor();
        await dlg.getByText("Не включать сданные на «2»",{exact:true}).click();
        await dlg.getByText("Сдано («2»)",{exact:true}).waitFor({state:"detached"});
        await dlg.getByText("Возврат",{exact:true}).waitFor();
      }
      const file = path.join(dir,"example."+ext);
      await dlg.locator("#jdFormat").selectOption(ext);
      page.once("dialog", d => d.accept(file));
      await dlg.getByRole("button",{name:"Сохранить…"}).click();
      await dlg.waitFor({state:"detached"});
      const result = page.getByRole("dialog",{name:"Долги по группе"});
      await result.getByText(file,{exact:true}).waitFor();
      await result.getByRole("button",{name:"Показать в папке"}).waitFor();
      await result.getByRole("button",{name:"Открыть",exact:true}).waitFor();
      await result.getByRole("button",{name:"Закрыть"}).click();
      await result.waitFor({state:"detached"});
      assert.ok(fs.statSync(file).size > 200);
    }
    assert.deepEqual(errors,[]);
    console.log("PASS: debtor dialog filters a submitted 2, retains returns, writes Word and Excel and remembers the choice");
  } finally { await browser?.close(); await servers.close(); fs.rmSync(dir,{recursive:true,force:true}); }
})().catch(err => {console.error(err);process.exitCode=1;});
