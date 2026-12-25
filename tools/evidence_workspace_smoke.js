// Из списка работ: реальный импорт, doc_view, смена файлов и сохранение оценки.
// Подменяется только результат модели, никакие материалы ей не отправляются.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

module.exports = async function checkEvidenceWorkspace(page,shots) {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(),"pv-workspace-"));
  const text = path.join(temp,"Пример отчёта.txt");
  const access = path.join(temp,"Расчёт.accdb");
  const phrase = "Объём выборки составляет 50 наблюдений";
  const content = [phrase, "Первое повторение.", "Первое повторение.", "<span>Значение</span>"].join("\n");
  fs.writeFileSync(text,content);
  fs.writeFileSync(access,require("./access_fixture")());
  const size = page.viewportSize();
  const view = await page.evaluate(() => S.view);
  const docs = [];
  let id;
  const modify = async route => {
    const response = await route.fetch();
    const work = await response.json();
    work.source_paths = [access];
    work.outcome = {...work.outcome,status:"done",final_grade:4,llm:{
      summary:"Требуется пояснение.",
      tasks:[{n:"Слайды 1–3 (титульный, оглавление, обзор результатов)",status:"верно",comment:"Тема, автор и основные выводы указаны. В тексте пояснения есть несколько обычных предложений, которые не должны идти по букве вниз."}],
      rubric:[{name:"Методика",points:3,max:5,comment:"Обоснуйте размер выборки.",quote:phrase}],
      error_details:[
        {text:"Неясно: «Первое повторение»."},
        {text:"Цитата без опоры",quotes:[{text:"Объём выборки составляет 500 наблюдений",hallucinated:false}]},
        {text:"Отвергнутая цитата",quote:phrase,hallucinated:true},
        {text:"Разметка: «<span>Значение</span>»."},
        {text:"В форме «Заказы» проверьте поле.",hallucinated:true,quotes:[{text:"Заказы",hallucinated:true}]},
        {text:"В отчёте «Заказы» проверьте итог."},
        {text:"В форме «Выдумка» есть ошибка.",path:"/чужая/база.accdb"}
      ]
    }};
    await route.fulfill({response,json:work});
  };
  const doc = req => { if (req.url().endsWith("/api/doc_view")) docs.push(req.postDataJSON().path); };
  const why = async (label, expect) => {
    const row = page.locator(".wk-details li").filter({hasText:label});
    await row.locator("[data-proof]").click();
    await row.locator(".wk-source").filter({hasText:expect}).waitFor();
  };
  try {
    await page.emulateMedia({reducedMotion:"reduce"});
    id = await page.evaluate(async path => {
      S.state = await api("add_paths",{kind:"works",paths:[path],group:"Проба",free_check:true});
      return S.state.added_ids[0];
    },text);
    assert.ok(id);
    await page.route("**/api/work",modify);
    page.on("request",doc);
    await page.click('[data-view="works"]');
    await page.click(`tr[data-id="${id}"] .item-title`);
    await page.locator("#wkReader .dv-ta, #wkReader .dv-plain").first().waitFor();
    assert.equal(await page.locator(".wk-viewer #dvEdit").count(),0);
    assert.equal(await page.locator("#drawer").getAttribute("aria-hidden"),"false");
    assert.equal(await page.locator("#drawer .dv-veil").count(),0);
    for (const width of [1380,920,650,390]) {
      await page.setViewportSize({width,height:750});
      const [a,b] = await page.locator(".wk-preview, .wk-review").evaluateAll(els=>els.map(e=>e.getBoundingClientRect().toJSON()));
      assert.ok(width>860 ? a.right<=b.left+1 : a.bottom<=b.top+1);
      assert.ok(b.right <= width && b.bottom <= 750);
      const overflow = await page.locator(".wk-bar,.wk-nav,.wk-details").evaluateAll(nodes=>nodes.filter(n=>n.scrollWidth>n.clientWidth+1).map(n=>n.className));
      assert.deepEqual(overflow,[]);
      const [title,chip,comment]=await page.locator(".wk-details .task-row").first().locator(":scope > *").evaluateAll(els=>els.map(e=>e.getBoundingClientRect().toJSON()));
      assert(title.right<=chip.left+1 && comment.top>=title.bottom-1 && comment.width>=Math.min(190,b.width*.65),
        "Название и статус в первой строке; пояснение занимает ширину второй строки");
      if(shots && (width===1380 || width===390)){
        fs.mkdirSync(shots,{recursive:true});
        await page.locator(".wk-details .task-row").first().evaluate(e=>e.scrollIntoView({block:"center"}));
        await page.waitForFunction(()=>!document.querySelector("#toasts")?.childElementCount,{},{timeout:20000});
        await page.screenshot({path:path.join(shots,"review-"+width+".png")});
      }
    }
    await page.setViewportSize(size);
    await page.click('[data-wk-go="wkGrade"]');
    await page.fill("#ovrComment","Сверено");
    await page.click('[data-wk-go="wkCriteria"]');
    await page.locator(".rub-table [data-proof]").press("Enter");
    await page.locator(".wk-source").filter({hasText:phrase}).waitFor();
    await page.locator(".criterion-mark").filter({hasText:phrase}).waitFor();
    await why("Неясно","несколько раз");
    await why("Цитата без опоры","Подтверждение не найдено");
    await why("Отвергнутая","Подтверждение не найдено");
    await why("Разметка","<span>Значение</span>");
    assert.equal(await page.locator(".wk-source span span").count(),0);
    await why("В форме «Заказы»","Форма «Заказы»");
    await page.locator("#wkReader .db-object-title").filter({hasText:"Приём заказа"}).waitFor();
    assert.match(await page.locator(".wk-details li").filter({hasText:"В форме «Заказы»"}).innerText(),/цитата не прошла проверку/);
    await why("В отчёте","Отчёт «Заказы»");
    await page.locator("#wkReader .db-object-title").filter({hasText:"Итог за месяц"}).waitFor();
    await why("В форме «Выдумка»","Подтверждение не найдено");
    assert.ok(docs.every(p => [text,access].includes(p)));
    assert.equal(await page.locator(".dv-veil").count(),0);
    assert.equal(await page.inputValue("#ovrComment"),"Сверено");
    await page.selectOption("#wkFile","0");
    await page.locator("#wkReader .dv-ta, #wkReader .dv-plain").first().waitFor();
    await page.click('[data-wk-go="wkGrade"]');
    await page.click('#ovr button[data-g="4"]');
    await page.click("#ovrSave");
    await page.locator("#drawer.on").waitFor({state:"detached"});
    await page.unroute("**/api/work",modify);
    const outcome = await page.evaluate(async id=>(await api("work",{id})).outcome,id);
    assert.equal(outcome.override_grade,4);
    assert.equal(outcome.override_comment,"Сверено");
    assert.equal(fs.readFileSync(text,"utf8"),content);
  } finally {
    page.off("request",doc);
    await page.unroute("**/api/work",modify);
    await page.setViewportSize(size);
    await page.emulateMedia({reducedMotion:null});
    await page.evaluate(async ({id,view})=>{
      closeDrawer();
      if (id) S.state=await api("remove",{kind:"works",id});
      go(view);
    },{id,view});
    fs.rmSync(temp,{recursive:true,force:true});
  }
};
