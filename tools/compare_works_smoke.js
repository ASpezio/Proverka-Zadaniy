// Две пары настоящих синтетических книг → импорт → карточка работы → сравнение.
// Без внешнего провайдера и чужих студенческих данных.
"use strict";
const assert = require("node:assert/strict"), fs = require("node:fs"), os = require("node:os"), path = require("node:path");
const holdResponse = require("./hold_smoke_response");
const execFileSync = require("node:child_process").execFileSync;
module.exports = async function compareWorks(page,shots) {
  const size=page.viewportSize(), view=await page.evaluate(()=>S.view);
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),"pv-compare-")), ids=[];
  const files=["A","B","C","D"].map(n=>path.join(dir,n+".xlsx"));
  try {
    execFileSync(process.env.PYTHON || (process.platform==="win32"?"python":"python3"),[path.join(__dirname,"quality/make_comparison_workbooks.py"),dir]);
    for (const file of files) {
      const id=await page.evaluate(async p=>{
        S.state=await api("add_paths",{kind:"works",paths:[p],group:"Сравнение",semester:"Тест сравнения",free_check:true});
        return S.state.added_ids[0];
      },file);
      assert.ok(id); ids.push(id);
    }
    const compare=(i,j)=>page.evaluate(async ([a,b])=>api("compare_works",{a,b}),[ids[i],ids[j]]);
    const sparse=await compare(0,1);
    assert.equal(sparse.score,null); assert.equal(sparse.denominator,0); assert.equal(sparse.exact,false);
    assert(sparse.a.segments.some(([v,k])=>k===3 && v.includes("ƒ → ")));
    assert(!JSON.stringify(sparse.a.segments).includes("скопированная из ячейки"));
    const rich=await compare(2,3);
    assert.equal(rich.score,100); assert.equal(rich.common,rich.denominator); assert(rich.common>=25);
    assert(rich.a.segments.some(([v,k])=>k===1 && v.includes("медианы")));
    const get=i=>page.evaluate(id=>api("work",{id}),ids[i]);
    assert(!(await get(0)).plag.some(p=>p.id===ids[1]));
    assert((await get(2)).plag.some(p=>p.id===ids[3] && p.score===rich.score && !p.exact));
    await page.click('[data-view="works"]');
    await page.click(`tr[data-id="${ids[0]}"] .item-title`);
    await page.locator(".cmp-pick summary").click();
    // Предыдущий выбор не должен открыться поверх нового или после его закрытия.
    await page.selectOption("#cmpPeer",ids[2]);
    const releaseOld = await holdResponse(page, "#cmpManual", "compare_works");
    await page.selectOption("#cmpPeer",ids[1]);
    await page.click("#cmpManual"); await page.waitForSelector(".cmp-veil.on");
    const dialog=page.locator(".cmp-modal");
    assert.match(await dialog.innerText(),/мало текста/);
    assert.match(await dialog.locator(".cmp-head").nth(1).innerText(),/B\.xlsx/);
    const shot=async n=>{if(shots){fs.mkdirSync(shots,{recursive:true});await page.screenshot({path:path.join(shots,n+".png")});}};
    for(const [w,h,theme,scale] of [[320,680,"notebook",1],[390,750,"notebook",1],[680,640,"glass",1],[920,720,"terminal",1.25],[1366,768,"notebook",1],[2048,1024,"terminal",1.5]]) {
      await page.evaluate(({theme,scale})=>{applyTheme("paper",theme);applyFonts({...settings(),font_size:scale>1?18:14.5});document.documentElement.style.zoom=String(scale);},{theme,scale});
      await page.setViewportSize({width:w,height:h});
      const boxes=await dialog.locator("#cmpClose,.cmp-text").evaluateAll(els=>els.map(e=>{
        const r=e.getBoundingClientRect();return [r.left,r.right,r.top,r.bottom,e.scrollWidth,e.clientWidth];}));
      for(const [l,r,t,b,sw,cw] of boxes){assert(l>=-1 && r<=w+1 && t>=-1 && b<=h+1,`${w} clipped: ${JSON.stringify(boxes)}`);assert(sw<=cw+1,`${w} horizontal overflow ${sw}/${cw}`);}
      if(w===390 || w===1366) await shot("comparison-"+w);
    }
    await page.uncheck("#cmpSync"); await page.locator(".cmp-text").first().evaluate(e=>{e.scrollTop=120;});
    await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
    assert.equal(await page.locator(".cmp-text").nth(1).evaluate(e=>e.scrollTop),0);
    await page.check("#cmpSync"); await page.locator(".cmp-text").first().evaluate(e=>{e.scrollTop=310;});
    await page.waitForFunction(()=>document.querySelectorAll(".cmp-text")[1].scrollTop>0);
    await page.keyboard.press("Escape"); await dialog.waitFor({state:"detached"});
    await releaseOld();
    assert.equal(await page.locator(".cmp-veil:not([inert])").count(),0,"Закрытое сравнение заменилось предыдущей парой");
    assert.equal(await page.locator("#drawer").getAttribute("aria-hidden"),"false");
    await page.evaluate(()=>closeDrawer()); await page.locator("#drawer.on").waitFor({state:"detached"});
    await page.click(`tr[data-id="${ids[2]}"] .item-title`); await page.click(`[data-cmp="${ids[3]}"]`);
    assert.match(await dialog.innerText(),/Сходство текста: 100 %/);
    await page.click("#cmpClose"); await dialog.waitFor({state:"detached"});
  } finally {
    await page.setViewportSize(size);
    await page.evaluate(async ({ids,view})=>{document.documentElement.style.zoom="";applyFonts();applyTheme(settings().theme||"paper");closeDrawer();for(const id of ids) S.state=await api("remove",{kind:"works",id});go(view);},{ids,view});
    fs.rmSync(dir,{recursive:true,force:true});
  }
};
