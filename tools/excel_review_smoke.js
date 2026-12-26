// Синтетические снимки doc_view или две локальные тестовые книги.
// Проверки только через кнопки, поля и клавиатуру просмотрщика.
"use strict";
const assert = require("node:assert/strict");

module.exports = async function checkExcelReview(page, files=null) {
  const pattern="**/api/doc_view";
  const work=files?.work || "/mock/Работа.xlsx", key=files?.key || "/mock/Ответ.xlsx";
  const number=n=>({v:String(n),raw:String(n),num:n});
  const fx=(raw,n)=>({...(n==null ? {v:""} : number(n)),raw,f:true});
  const sheet=(name,cells,rows=30,cols=10)=>({name,cells,cols,rows,heights:{},widths:Array(cols).fill(100),merges:[],drawings:[]});
  function fixture(answer) {
    const data=sheet("Исх. данные",{A2:number(2)});
    const totals=sheet(answer?"расчёт":"Расчёт",{
      A1:number(2), B1:number(3), C1:fx("=СУММ(A1:B1)+'Исх. данные'!$A$2",7),
      D1:answer ? fx("=C1",7) : number(7),
      E1:answer ? fx("=C1",7) : {v:"7",raw:"7",valueType:"text"},
      F1:fx("='[1]Внешний лист'!A1"),
      G1:fx('=ЕСЛИ(A1>0;"A12";LOG10(B1))'),
      H1:{raw:"<b>42</b>",v:"<b>42</b>",valueType:"text"},
      A2:number(answer?0:1),
      D2:fx(answer?"=A1+B1":"=B1+A1",5),
      D3:fx("=A1+B1",answer?5:6), D4:fx("=0",0),
      D5:answer ? fx("=A1",2) : number(2), C5:fx("=A1:B1",2)
    });
    if (!answer) totals.arrays=["C5:D5"];
    const big=sheet("Большой",{ET3000:number(answer?4:5)},3000,150);
    big.truncated=true;
    return {kind:"xlsx",path:answer?key:work,name:answer?"Ответ.xlsx":"Работа.xlsx",styles:[],editable:true,
      sheets:answer?[data,totals,big]:[totals,data,big,sheet("Особый",{})]};
  }
  let unhold, gate;
  if (!files) await page.route(pattern,async route=>{
    const path=route.request().postDataJSON().path;
    if (gate && path===key) await gate;
    return route.fulfill({json:fixture(path===key)});
  });
  const clickCell=async ref=>page.click('.dv-grid td[data-ref="'+ref+'"]');
  const selectRange=async text=>{
    await page.fill("#xrRange",text);
    await page.press("#xrRange","Enter");
  };
  const pick=async (i,path)=>{
    page.once("dialog", d=>d.accept(path));
    if (!files) gate=new Promise(resolve=>{unhold=resolve;});
    await page.click("#xrFile"+i);
    if (!files) {
      try { await page.locator("#xrFile"+i+'[aria-busy="true"]').filter({hasText:"Читаю книгу"}).waitFor(); }
      finally { unhold(); gate=null; }
    }
    await page.locator("#xrSheet"+i+":enabled").waitFor();
  };
  const counts=selector=>page.locator(selector).count();
  const inspector=()=>page.innerText(".xr-inspector");
  const writes=[];
  const onRequest=req=>{ if(/\/api\/(doc_save|open_path|open_url)$/.test(req.url())) writes.push(req.url()); };
  page.on("request",onRequest);
  try {
    if (files) await page.click('button[data-view-doc$="Работа.xlsx"]');
    else await page.evaluate(path=>openDocView(path),work);
    await clickCell("C1");
    assert.match(await inspector(),/Сохранённый результат: 7/);
    assert.deepEqual(await page.locator(".xr-inspector button.xr-source").allTextContents(),["A1 · 2","B1 · 3","Исх. данные!A2 · 2"]);
    await page.click('[data-xr-sheet="1"][data-xr-ref="A2"]');
    assert.equal(await page.textContent(".dv-tab.on"),"Исх. данные");
    await page.click("[data-xr-back]");
    assert.equal(await page.textContent("#dvRef"),"C1");
    await clickCell("D1"); assert.match(await inspector(),/Число/);
    await clickCell("E1"); assert.match(await inspector(),/Текст/);
    await clickCell("F1"); assert.equal(await counts(".xr-inspector button.xr-source"),0);
    assert.match(await inspector(),/Нет сохранённого результата/);
    await clickCell("G1"); assert.deepEqual(await page.locator(".xr-inspector .xr-source").allTextContents(),["A1 · 2","B1 · 3"]);
    await clickCell("H1"); assert.equal(await counts(".xr-inspector b"),0);
    await clickCell("D5"); assert.match(await inspector(),/Результат массива.*C5/);
    await clickCell("D4"); assert.match(await inspector(),/результат: 0/);
    await page.click("#xlCompare");
    await pick(0,key);
    await page.locator("#xrSummary").filter({hasText:"Отличий: 6"}).waitFor();
    assert.equal(await page.inputValue("#xrSheet0"),"1");
    assert.equal(await page.inputValue("#xrSheet1"),"0");
    assert.equal(await counts(".xr-replaced"),2);
    assert.match(await page.textContent("#xrCurrent"),/D1 · Число вместо формулы/);
    await page.click("#xrNext");
    assert.match(await page.textContent("#xrCurrent"),/E1 · Разные типы ячеек/);
    await page.click("#xrNumbers");
    assert.match(await page.textContent("#xrCurrent"),/D1/);
    await selectRange("$D$2:D3");
    assert.equal(await page.textContent("#xrSummary"),"Отличий: 2");
    assert.equal(await counts(".xr-replaced"),0);
    assert.equal(await counts(".xr-diff"),4);
    assert.match(await page.textContent("#xrCurrent"),/D2 · Разные формулы/);
    await page.check("#xrFormulas");
    assert.match(await page.locator('[data-xr-cell="D2"]').first().innerText(),/=A1\+B1/);
    await page.click("#xrNext");
    assert.match(await page.textContent("#xrCurrent"),/D3 · Разные сохранённые результаты/);
    await selectRange("A1:XFD1048576");
    assert.equal(await page.getAttribute("#xrRange","aria-invalid"),"true");
    assert.equal(await counts(".xr-diff"),0);
    await selectRange("D5");
    assert.equal(await counts(".xr-replaced"),0); // в работе здесь формула массива
    await selectRange("");
    await page.selectOption("#xrSheet1","3");
    assert.match(await page.textContent("#xrNotice"),/совпадения по имени нет/);
    assert.equal(await counts(".xr-cell"),0);
    await page.check("#xrManual");
    await page.selectOption("#xrSheet0","0");
    assert.equal(await page.inputValue("#xrSheet1"),"3");
    assert.equal(await counts(".xr-diff"),2);
    await page.uncheck("#xrManual");
    assert.equal(await page.inputValue("#xrSheet1"),"1");
    await page.selectOption("#xrSheet1","2");
    assert.equal(await page.inputValue("#xrSheet0"),"2");
    assert.match(await page.textContent("#xrNotice"),/область просмотра/);
    assert.ok(await counts(".xr-cell")<2200);
    await page.locator('[data-xr-cell="ET3000"].xr-diff').first().waitFor();
    await page.locator(".xr-scroll").last().evaluate(g=>g.scrollTo(1200,15432));
    await page.waitForFunction(()=>[...document.querySelectorAll(".xr-scroll")].every(g=>g.scrollLeft===1200 && g.scrollTop===15432));
    await page.locator(".xr-scroll").first().evaluate(g=>g.scrollTo(0,0));
    await page.waitForFunction(()=>[...document.querySelectorAll(".xr-scroll")].every(g=>g.scrollLeft===0 && g.scrollTop===0));
    await page.keyboard.press("Escape");
    await page.locator(".xr-veil").waitFor({state:"detached"});
    assert.equal(await page.textContent("#dvRef"),"D4");
    assert.deepEqual(writes,[]);
  } finally {
    page.off("request",onRequest);
    if (!files) await page.unroute(pattern);
    if (await counts("#xrClose")) await page.click("#xrClose");
    if (await counts("#dvClose")) await page.click("#dvClose");
    await page.locator(".dv-veil").waitFor({state:"detached"});
  }
};
