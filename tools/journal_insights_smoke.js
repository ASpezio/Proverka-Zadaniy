// Синтетические получатели: импорт, фильтр семестра, защита от перепутанных
// отзывов и запись отдельных локальных PDF без сети и без печати.
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const assert = require("node:assert/strict");
const {PDFDocument} = require("../ui/vendor/pdf-lib.min.js");

module.exports = async function journalInsights(browser, base) {
  const page = await browser.newPage({viewport:{width:1160,height:720}});
  const errors = [];
  page.on("pageerror", e=>errors.push(e.message));
  page.setDefaultTimeout(7500);
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "pv-pdf-test-"));
  const names = ["Ирисов Константин", "Лазурева Анна"];
  const group = "ТестОтзыв-2";
  const paths = ["Ирисов ПР1", "Ирисов ПР2", "Лазурева ПР1"].map((n,i)=>{
    const dest = path.join(root,n+".txt");
    fs.writeFileSync(dest,"Пример данных "+i);
    return dest;
  });
  const clickSave = async () => {
    await page.check("#jiVerified");
    page.once("dialog", dialog=>dialog.accept(root));
    await page.click("#jiSave");
  };
  try {
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    await page.evaluate(async ({names,group,paths})=>{
      localStorage.setItem("jexpCols",JSON.stringify({__round:"0.6"}));
      // Синтетическая настройка стенда: API снимка и применения без ожидания модального окна внутри evaluate.
      const rosterParams={group,names};
      const rosterPlan=await api("operation_preview",{target:"journal_roster",params:rosterParams});
      await api("operation_apply",{target:"journal_roster",params:rosterParams,revision:rosterPlan.revision});
      for (const [code,semester,grade] of [["ПР1","I",4],["ПР2","I",5],["ПР3","II",2]]) {
        await api("journal_topic",{group,code,topic:{kind:"work",semester}});
        await api("journal_set",{group,code,student:names[0],grade});
      }
      const imported = await api("add_paths",{paths,group,kind:"works",free_check:true});
      if (imported.added_ids.length !== 3) throw Error(JSON.stringify(imported.errors));
      for (const [i,id] of imported.added_ids.entries()) {
        await api("set_override",{id,grade:3+i});
        const text = i===2 ? "Исправить заголовок." : "Проверьте формулу "+i+".";
        const {review_token} = await api("feedback",{id});
        await api("feedback",{id,review_token,mode:"save",text:i===2 ? text+" ОченьДлинноеСлово".repeat(240) : text});
      }
      S.jGroup=group; S.sel.clear();
      S.state = await api("state");
      S.repGroups=[group];
      S.filters.rGroup=group;
    },{names,group,paths});
    await page.click('[data-view="journal"]');
    // Скрытие итога выборки не должно менять итог семестра, другие ячейки или расчёты.
    const allTotal = '.jt [data-j-total="selection_result"]';
    const widths = () => page.locator(".jt tr").evaluateAll(rows=>rows.map(row=>Array.from(row.cells).reduce((n,c)=>n+c.colSpan,0)));
    const showSelection = async show => {
      await page.click("#jCols");
      const checkbox=page.locator('[data-jh="selection_result"]');
      assert.equal(await checkbox.isChecked(), !show);
      assert.equal(await checkbox.locator("..").innerText(), "Итог по выборке");
      assert(await page.isChecked('[data-jh="semester_result"]'));
      await checkbox.setChecked(show);
      await page.click(".modal-veil.on [data-close2]");
    };
    await page.locator('.jt th[data-j-total="selection_result"]').waitFor();
    assert.equal(await page.locator(allTotal).count(),names.length+1);
    const before = await widths();
    await showSelection(false);
    assert.equal(await page.locator(allTotal).count(),0);
    assert.deepEqual(await widths(),before.map(n=>n-1));
    await page.reload();
    await page.locator("#app .page-head").waitFor();
    await page.evaluate(group=>{ S.jGroup=group; S.repGroups=[group]; S.filters.rGroup=group; S.sel.clear(); },group);
    await page.click('[data-view="journal"]');
    await page.locator(".jt td.cell").first().waitFor();
    assert.equal(await page.locator(allTotal).count(),0);
    assert.deepEqual(await widths(),before.map(n=>n-1));
    await page.selectOption("#jfSem","I");
    await page.locator('.jt th[data-j-total="semester_result"]').waitFor();
    await page.selectOption("#jfSem","");
    await page.locator('.jt th[data-j-total="semester_result"]').waitFor({state:"detached"});
    await showSelection(true);
    assert.deepEqual(await widths(),before);
    await page.selectOption("#jfSem","I");
    await page.locator('.jt th.sum').filter({hasText:"Итог за семестр"}).waitFor();
    const grade=page.locator('[data-jr-final="Ирисов Константин"]');
    assert.equal(await grade.innerText(),"4");
    await grade.click();
    const detail = await page.innerText(".ji-calc");
    assert.match(detail,/9 ÷ 2 ≈ 4,5 → 4/);
    assert.match(detail,/1\/2/);
    assert.match(detail,/ПР2/);
    assert.doesNotMatch(detail,/ПР3/);
    await page.click(".modal-veil.on [data-close]");
    // Без настоящих ответов модели: UI получает тот же снимок, что и из
    // pedagogy::from_journal (преобразование в матрицу проверяет Rust).
    await page.route("**/api/learning",route=>{
      const s=route.request().postDataJSON();
      const c={pct:75,points:3,max:4};
      return route.fulfill({json:s.group===group && s.f_semester==="I" ? {
        codes:["ПК-1","УК-2"], rows:[{name:names[0],cells:[c,null],evidence:[
          {code:"ПК-1",work:"ПР1 · I",criterion:"Точность <формулы>",points:3,max:4},
          {code:"УК-2",work:"ПР2 · I"}]}],total:{name:"Группа",cells:[c,null]}
      }:{codes:[]}});
    });
    await page.click("#jFgos");
    await page.click('th [data-comp="0"]');
    assert.match(await page.innerText(".ji-support"),/Точность <формулы>/);
    await page.click('[data-person="0"][data-comp="1"]');
    assert.match(await page.innerText(".ji-support"),/Недостаточно данных/);
    await page.click(".modal-veil.on [data-close]");
    await page.click('[data-view="report"]');
    await page.click("#fbPdf");
    await page.locator("[data-recipient]").first().waitFor();
    assert.equal(await page.locator("[data-recipient]").count(), 2);
    assert(await page.isDisabled("#jiSave"));
    const first = page.locator(".ji-packet").filter({hasText:names[0]});
    await first.locator("summary").click();
    assert.equal(await first.locator(".ji-review").count(),2);
    assert.match(await first.innerText(),/Проверьте формулу/);
    assert.doesNotMatch(await first.innerText(),/Лазурева|заголовок/);
    await page.check("#jiVerified");
    await page.uncheck('[data-recipient="1"]');
    assert(await page.isDisabled("#jiSave"));
    await page.check('[data-recipient="1"]');
    await clickSave();
    // На загруженной машине растеризация нескольких страниц занимает дольше обычного действия.
    await page.locator("#jiStatus").filter({hasText:"Сохранено PDF: 2 из 2"}).waitFor({timeout:45000});
    const savedBatch = page.getByRole("dialog",{name:"Персональные отзывы PDF"});
    await savedBatch.getByRole("button",{name:"Открыть папку",exact:true}).waitFor();
    assert.equal(await savedBatch.getByRole("button",{name:"Открыть",exact:true}).count(),0);
    await savedBatch.getByRole("button",{name:"Закрыть"}).click();
    await savedBatch.waitFor({state:"detached"});
    const outputs=fs.readdirSync(root).filter(x=>x.endsWith(".pdf"));
    assert.equal(outputs.length,2);
    const original=outputs.map(file=>fs.readFileSync(path.join(root,file)));
    for (const [i,bytes] of original.entries()) {
      const pages = (await PDFDocument.load(bytes)).getPageCount();
      if (outputs[i].includes("Лазурева")) assert(pages > 1);
      else assert.equal(pages,1);
    }
    await page.click(".modal-veil.on [data-close]");
    await page.locator("#jiSave").waitFor({state:"detached"});
    await page.locator("[data-rep-check]").first().check();
    await page.click("#fbPdf");
    await page.locator("[data-recipient]").first().waitFor();
    assert.equal(await page.locator("[data-recipient]").count(),1);
    await clickSave();
    await page.locator("#jiStatus").filter({hasText:"уже существует"}).waitFor({timeout:45000});
    for (const [i,file] of outputs.entries()) assert(fs.readFileSync(path.join(root,file)).equals(original[i]));
    assert.deepEqual(errors,[]);
  } finally {
    await page.close();
    fs.rmSync(root,{recursive:true,force:true});
  }
};
