// Регрессии проверки работ и журнала. Только вымышленные данные.
const assert = require("node:assert/strict");

async function frozenHeaders(page) {
  const pattern = "**/api/journal_preview";
  const rows = Array.from({ length: 60 }, (_, i) => [String(i+1), "Студент " + (i+1), ...Array(24).fill("4")]);
  const block = { title:"Журнал", heads:["№", "Студент", ...Array.from({ length: 24 }, (_, i) => "ПР"+(i+1))],
    rows, fills:rows.map(r => r.map(() => "")) };
  const sheet = {name:"Журнал", widths:[5, 28, ...Array(24).fill(10)], frozen:2,
    blocks:[block,{...block, title:"Посещаемость", heads:["№","ФИО", ...Array(24).fill("Дата")]}]};
  await page.route(pattern, route => route.fulfill({ json:{ pages:route.request().postDataJSON().format === "docx" ? [] : [sheet] }}));
  try {
    await page.evaluate(() => {
      const form = document.createElement("form");
      form.innerHTML = '<input data-jp="attendance"><input id="jeSkills"><input id="jeRoundAvg">';
      form.dataset.format = "xlsx";
      journalPreview(form, () => ({}), () => {});
    });
    await page.locator(".jp-grid").waitFor();
    const positions = await page.evaluate(async () => {
      const area = document.querySelector(".jp-scroll");
      await Promise.allSettled(area.closest(".modal").getAnimations().map(anim => anim.finished));
      const vals = [];
      for (const body of area.querySelectorAll("tbody")) {
        const name = body.querySelector("td.jp-name"), fields = body.querySelector(".jp-fields");
        area.scrollTo(85,0);
        const first = name.getBoundingClientRect();
        area.scrollTo(550, first.top - area.getBoundingClientRect().top + 150);
        await new Promise(requestAnimationFrame);
        const rect = area.getBoundingClientRect();
        const head = fields.querySelector(".jp-name").getBoundingClientRect();
        const onTop = document.elementFromPoint(head.left+8,head.top+8);
        const no = body.querySelector("td.jp-fixed").getBoundingClientRect();
        vals.push({ aligned:Math.abs(first.left-name.getBoundingClientRect().left)<1 &&
          Math.abs(no.right-head.left)<1 && Math.abs(no.left-fields.querySelector("th.jp-fixed").getBoundingClientRect().left)<1,
          frozen:head.top>=rect.top && head.bottom<rect.top+90 && area.scrollLeft>100,
          title:onTop?.textContent });
      }
      return vals;
    });
    assert.deepEqual(positions,[{aligned:true,frozen:true,title:"Студент"},{aligned:true,frozen:true,title:"ФИО"}]);
  } finally {
    await page.click("#jpClose");
    await page.unroute(pattern);
  }
}

async function practiceChart(page) {
  // Не изменяем сам журнал: проверяем обработчики вкладки на синтетическом ответе.
  const path = "**/api/journal";
  const names = ["Лесовиков Мирон", "Громобоева Злата", "Медовиков Савва", "Сказкина Зоя", "Ручейкова Мила"];
  const cells = [{grade:4}, null, {grade:2,file:"не сдано"}, {grade:2}, {grade:5,flag:"no_variant"}];
  const fixture = {name:"Учебная группа", roster:names, topics:[
    {code:"ПР1",title:"Итоги <пример>",kind:"work"},
    {code:"ПР2",kind:"work"}, {code:"Тест",kind:"test"}
  ], students:names.map((name,i)=>({name, in_roster:true, cells:{"ПР1":cells[i],"ПР2":{grade:5}}}))};
  const initial = await page.evaluate(()=>({view:S.view,group:S.jGroup,mode:S.jMode}));
  await page.route(path, route=>route.fulfill({json:{groups:[fixture],filter:{semester:"2"},semesters:["1","2"],subjects:[]}}));
  try {
    await page.evaluate(()=>{ S.jMode="grades"; go("journal"); });
    await page.click("#jPractice");
    await page.locator(".practice-chart").waitFor();
    assert.equal(await page.locator(".pc-row").count(),2);
    assert.deepEqual(await page.locator(".pc-row").first().locator(".pc-counts button").allTextContents(),["1","2","2"]);
    await page.click('.pc-bar [data-practice="0"][data-status="missing"]');
    assert.deepEqual((await page.locator(".pc-list strong").allTextContents()).sort(), names.slice(1,3).sort());
    await page.click('.pc-counts [data-practice="0"][data-status="look"]');
    assert.deepEqual((await page.locator(".pc-list strong").allTextContents()).sort(), names.slice(3).sort());
    await page.click('.pc-topic[data-practice="1"]');
    assert.equal(await page.locator(".pc-list li").count(),5);
    await page.keyboard.press("Escape");
    await page.locator(".practice-chart").waitFor({state:"detached"});
  } finally {
    await page.unroute(path);
    await page.evaluate(({view,group,mode})=>{ S.jGroup=group; S.jMode=mode; S.journal=null; go(view); },initial);
  }
}

async function batchProgress(page) {
  const values = await page.evaluate(() => {
    const {view,state,run,qf,qOpen,qMore,queueOrder,checkSet,checkGroup} = S;
    try {
      go("check");
      const rows = Array.from({length:28},(_,i)=>({
        id:"fake"+i,name:"Отчёт"+i+".xlsx",student:"Студент "+(i+1),student_in_roster:true,
        group:"Группа 1",free_check:true,outcome:{status:i<12?"done":"queued",final_grade:i<12?4:null}
      }));
      Object.assign(S,{state:{...state,works:rows},qf:{st:"all"},qOpen:{},qMore:{},checkSet:"",checkGroup:"",
        run:{...run,id:51,running:true,started:Date.now(),done:12,total:28,progress:new Map(),snapshotSeq:1}});
      renderQueue();
      const position = () => $$('.q-item').map(el=>[el.dataset.id,el.offsetTop]);
      const first = position();
      const key = '.q-item[data-id="fake12"]';
      $(key+" .q-name").focus({preventScroll:true});
      const emit = (run_seq,phase,message) => devHandlers.progress.forEach(f=>f({
        run_id:51,run_seq,work_id:"fake12",status:"running",phase,message
      }));
      emit(2,"llm","Проверка · Модель 1");
      const active = $(key);
      emit(3,"second","Перепроверка · Модель 2");
      emit(2,"llm","Запоздавшее событие");
      const label = $("#progNow").textContent, phase = $(key+" .q-phase").textContent;
      const kept = active===$(key) && document.activeElement.matches(key+" .q-name");
      rows[12].outcome = {status:"done",final_grade:5,llm:{summary:"Отзыв ".repeat(100)}};
      renderQueue();
      return {kept,label,phase,count:$("#progText").textContent, ready:$("#qCount").textContent,
        stable: JSON.stringify(position())===JSON.stringify(first) && document.activeElement.matches(key+" .q-name")};
    } finally {
      Object.assign(S,{state,run,qf,qOpen,qMore,queueOrder,checkSet,checkGroup});
      go(view);
    }
  });
  assert.deepEqual(values,{kept:true,label:"Студент 13: Перепроверка · Модель 2",phase:"Перепроверка · Модель 2",
    count:"Обработано 12 из 28", ready:"готово 13 из 28", stable:true});
}

async function remarkJumps(page) {
  const guards = await page.evaluate(() => {
    const merged = workRemarks({path:"Раздел.xlsx",source_paths:["Смета.xlsx"]});
    return {
      ambiguous:merged.render("Формула D14"),
      explicit:merged.render("Смета.xlsx: итог без формулы: Отчёт!C2",null,"formula").includes("data-cell-jump"),
      at:remarkCells("Лист 2!b3: неверный результат"), invalid:remarkCells("Неверная ячейка XFE15")
    };
  });
  assert.deepEqual(guards,{ambiguous:"Формула D14",explicit:true,at:[{sheet:"Лист 2",ref:"B3"}],invalid:[]});
  const workAPI = "**/api/work", docAPI = "**/api/doc_view";
  const report = {id:"exam",name:"Расчёт.xlsx",path:"/test/Расчёт.xlsx",source_paths:[],
    free_check:true,student:"Лесовиков Мирон",student_in_roster:true,group:"Тест",scan:{evidence:[]},
    text:"Здесь одна цитата.\nПовторная фраза. Повторная фраза.",hidden:[],
    excel_findings:["значения без формул в Лист итогов!B4:B6, D7 (соседние ячейки столбца считаются формулами)"],
    outcome:{status:"done",final_grade:4,llm:{
      tasks:[{n:2,status:"ошибка",comment:"Неверная формула в D14"}],
      subject_check:{excel:[{message:"В целевой ячейке нет формулы",status:"fail",sheet:"",cell:"E7"}]},
      error_details:[{text:"Проверьте 'Лист итогов'!$D$414"},
        {text:"Вымышленная ячейка D12",hallucinated:true},{text:"Нет данных для сравнения"},
        {text:"Лишняя «одна цитата»"},{text:"«Повторная фраза» встретилась дважды"},
        {text:"Формула из Отсутствует!E2"}]
    }}};
  const sheet = name=>({name,rows:450,cols:10,widths:Array(10).fill(100),heights:{},merges:[],drawings:[],cells:{}});
  const book = {kind:"xlsx",styles:[],sheets:[sheet("Вход"),sheet("Лист итогов")]};
  book.sheets[1].cells.D414={v:"123",f:true,raw:"=D12"};
  const requests = [];
  await page.route(workAPI, route=>route.fulfill({json:report}));
  await page.route(docAPI, route=>{
    requests.push(route.request().postDataJSON().path);
    return route.fulfill({json:book});
  });
  const cell = async (target,tab) => {
    await page.locator(`.dv-grid td.on.error-location[data-ref="${target}"]`).waitFor();
    assert.equal(await page.locator(".dv-tab.on").textContent(),tab);
  };
  try {
    await page.emulateMedia({reducedMotion:"reduce"});
    await page.evaluate(()=>openWork("exam",["exam"]));
    const links = page.locator("#drawerBody .remark-link");
    assert.equal(await links.filter({hasText:/Вымышленная|сравнения|Повторная/}).count(),0);
    await links.filter({hasText:"Лишняя"}).click();
    assert.equal(await page.locator("#wdText mark.flash").textContent(),"одна цитата");
    const excelRemark = page.locator(".wk-details li").filter({hasText:"Проверьте"});
    await excelRemark.locator("[data-proof]").click();
    await excelRemark.locator(".wk-source").filter({hasText:"Лист итогов!D414 · формула: =D12 · значение: 123"}).waitFor();
    await cell("D414","Лист итогов");
    await page.locator(".task-row [data-proof]").click();
    await page.locator(".task-row .wk-source").filter({hasText:"Лист не указан"}).waitFor();
    await links.filter({hasText:"Проверьте"}).click();
    await cell("D414","Лист итогов");
    assert.equal(await page.locator("#dvFx").inputValue(),"=D12");
    const {shown,still} = await page.locator(".dv-grid td.on").evaluate(td=>{
      const wrap = td.closest(".dv-grid-wrap").getBoundingClientRect(), pos = td.getBoundingClientRect();
      return {shown:pos.top>wrap.top+20 && pos.bottom<=wrap.bottom,still:getComputedStyle(td).animationName==="none"};
    });
    assert.ok(shown && still);
    await page.locator(".task-row").filter({hasText:"Неверная формула"}).locator("[data-cell-jump]").click();
    await page.locator('[data-jump-sheet="1"]').waitFor();
    assert.equal(await page.locator(".dv-grid td.on").count(),0);
    await page.click('[data-jump-sheet="1"]');
    await cell("D14","Лист итогов");
    await links.filter({hasText:"В целевой"}).click();
    await cell("E7","Вход");
    await links.filter({hasText:"→ Лист итогов!D7"}).click();
    await cell("D7","Лист итогов");
    const gone = page.locator(".wk-details li").filter({hasText:"Отсутствует"});
    await gone.locator("[data-proof]").click();
    await gone.locator(".wk-source").filter({hasText:"Подтверждение не найдено"}).waitFor();
    await links.filter({hasText:"Отсутствует"}).click();
    await page.locator(".dv-target").waitFor();
    assert.match(await page.locator(".dv-target").textContent(),/не найден/);
    assert.equal(await page.locator(".error-location").count(),0);
    // Все переходы остаются в том же просмотрщике и не скачивают
    // книгу снова. Для разметки оценка и источник не меняются.
    assert.deepEqual(requests,[report.path]);
    assert.equal(await page.locator(".dv-veil").count(),0);
    assert.ok(await page.isVisible(".wk-review"));
  } finally {
    await page.emulateMedia({reducedMotion:null});
    await page.evaluate(()=>closeDrawer());
    await page.unroute(workAPI);
    await page.unroute(docAPI);
  }
}

module.exports = async page => {
  await remarkJumps(page);
  await require("./evidence_workspace_smoke")(page);
  await require("./compare_works_smoke")(page);
  await batchProgress(page);
  await frozenHeaders(page);
  await practiceChart(page);
};
