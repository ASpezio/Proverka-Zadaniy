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
    // Two semesters share the public label; protected blanks must survive a stale bulk request too.
    for (const [code,extra] of [["Без двойки",{no_two:true}],["По желанию",{no_debt:true}],
      ["ПР1",{semester:"1 семестр"}],["ПР1",{semester:"2 семестр"}]]) {
      await api("journal_topic",{group,code,create_only:true,topic:{kind:"work",subject:"Excel",deadline:"2000-02-01T10:00",...extra}});
    }
    const before = (await api("journal")).groups.find(g => g.name === group);
    const topics = before.topics.filter(t => t.code_label === "ПР1" || t.code === "ПР1");
    assert.equal(topics.length,2);
    const protectedCodes = ["Без двойки","По желанию"];
    const bulk = {group,codes:[...protectedCodes,...topics.map(t=>t.code)],grade:2};
    const preview = await api("operation_preview",{target:"journal_fill",params:bulk});
    assert.ok(preview.lines.some(s => s.includes("новых оценок — 2,")),preview.lines.join("\n"));
    await page.reload();
    await page.locator('[data-view="journal"]').click();
    for (const code of protectedCodes) {
      await page.locator(`th[data-topic="${code}"]`).click();
      await page.locator("#tpSave").waitFor();
      assert.equal(await page.locator("#tpFill").count(),0);
      await page.keyboard.press("Escape");
      await page.locator("#drawer.on").waitFor({state:"detached"});
    }
    await page.locator(`th[data-topic="${topics[0].code}"]`).click();
    assert.ok(await page.locator("#tpFill").isEnabled());
    await page.locator("#tpNoTwo").check();
    assert.ok(await page.locator("#tpFill").isDisabled());
    await page.keyboard.press("Escape"); // Не сохранять этот флаг.
    await page.locator("#drawer.on").waitFor({state:"detached"});
    await page.locator("#jFill").click();
    const confirm = page.getByRole("alertdialog").filter({hasText:"Подтвердите"});
    const question = await confirm.innerText();
    assert.match(question,/2 клеток/);
    for(const text of ["Excel","1 семестр","2 семестр"]) assert.ok(question.includes(text),question);
    for(const text of [...protectedCodes,"@pv-pr:"]) assert.ok(!question.includes(text),question);
    await confirm.getByRole("button",{name:"Да",exact:true}).click();
    const apply = page.getByRole("alertdialog").filter({hasText:"Оценки за несданные работы"});
    await apply.getByRole("button",{name:"Применить"}).click();
    await page.getByText("Поставлено «2»: 2",{exact:true}).waitFor();
    const cells = (await api("journal")).groups.find(g=>g.name===group).students[0].cells;
    for(const code of protectedCodes) assert.equal(cells[code]?.raw ?? null,null);
    for(const {code} of topics) assert.equal(cells[code].raw,2);
    assert.equal(cells["Сдано"].raw,2);
    assert.equal(cells["Возврат"].raw,0);
    console.log("PASS: bulk grade preview and save protect optional topics, distinguish scoped topics and preserve returns");
    assert.deepEqual(errors,[]);
    console.log("PASS: debtor dialog filters a submitted 2, retains returns, writes Word and Excel and remembers the choice");
  } finally { await browser?.close(); await servers.close(); fs.rmSync(dir,{recursive:true,force:true}); }
})().catch(err => {console.error(err);process.exitCode=1;});
