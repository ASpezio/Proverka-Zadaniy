// Синтетические работы. Задерживаем ответ после отправки запроса из настоящей
// карточки. Проверка генерации без автосохранения в ядре — в feedback.rs.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");

module.exports = async function reviewCard(browser, base) {
  const page = await browser.newPage({viewport:{width:1250,height:800},reducedMotion:"reduce"});
  page.setDefaultTimeout(8000);
  const errors = [], changes = [], ids = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("request", r => {
    if (r.url().endsWith("/api/set_override")) changes.push(r.postDataJSON());
  });
  const dir = fs.mkdtempSync(path.join(os.tmpdir(),"pv-card-"));
  const paths = ["Первая работа", "Вторая работа"].map((name,i) => {
    const file = path.join(dir,name+".txt");
    fs.writeFileSync(file,"Тестовый ответ №"+(i+1));
    return file;
  });
  const row = id => 'tr[data-id="'+id+'"] .item-title';
  const open = async id => {
    await page.click(row(id));
    await page.locator("#drawer.on #fbOpen").waitFor();
  };
  const closed = () => page.locator("#drawer.on").waitFor({state:"detached"});
  const close = async () => { await page.click("#drawerClose"); await closed(); };
  const outcome = id => page.evaluate(async id => (await api("work",{id})).outcome,id);
  const delay = async (target, method, fake) => {
    const url = "**/api/"+method;
    let hold;
    const pending = new Promise(resolve => { hold = resolve; });
    await page.route(url, route => hold(route), {times:1});
    await Promise.all([page.waitForRequest(url), page.click(target)]);
    const route = await pending, original = route.request();
    const response = fake ? {json:fake(original.postDataJSON())} : {response:await route.fetch()};
    return async () => {
      const loaded = page.waitForResponse(r => r.request() === original);
      await route.fulfill(response);
      await (await loaded).finished();
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    };
  };
  const draft = ({id,review_token}) => ({id,review_token,text:"Чужой черновик"});
  try {
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    ids.push(...await page.evaluate(async paths => {
      const group = "Тест карточек";
      const r = await api("add_paths",{kind:"works",paths,group,free_check:true});
      const byPath = paths.map(p => r.works.find(w => w.path === p).id);
      S.state = await api("set_override",{id:byPath[1],grade:4});
      S.filters.wGroup = S.filters.rGroup = group;
      S.repGroups = [group];
      S.sel.clear();
      return byPath;
    }, paths));
    const [a,b] = ids;
    assert.equal(ids.length,2);
    changes.length = 0;
    await page.click('[data-view="works"]');
    let clears = 0;
    await page.route("**/api/clear", route => { ++clears; return route.abort(); });
    await page.click("#clearWorks");
    await page.locator('.ask-veil.on [data-a="0"]').press("Enter");
    await page.locator(".ask-veil").waitFor({state:"detached"});
    assert.equal(clears,0);

    // Даже самый первый запрос карточки может вернуться не по порядку.
    const first = await delay(row(a),"work");
    await open(b);
    await first();
    assert.match(await page.innerText("#drawerBody"),/Вторая работа/);
    await close();
    await open(a);
    await page.fill("#ovrAny","4,7");
    await page.fill("#ovrAny","");
    await page.click("#ovrSave");
    await page.click('#ovr [data-g="5"]');
    await page.fill("#ovrAny","1,9");
    await page.click("#ovrNext");
    await page.fill("#ovrAny","4abc");
    await page.press("#ovrAny","Control+Enter");
    assert.equal(await page.getAttribute("#ovrAny","aria-invalid"),"true");
    assert.equal(changes.length,0);
    await page.fill("#ovrAny","4,75");
    await page.click("#ovrSave");
    await closed();
    assert.equal((await outcome(a)).override_grade,4.75);
    assert.equal(changes.at(-1).confirm_grade,true);

    await open(a);
    const lateInitial = await delay("#fbOpen","feedback");
    await close();
    await open(b);
    await page.click("#fbOpen");
    await page.fill("#fbText","Мой текст");
    await lateInitial();
    assert.equal(await page.inputValue("#fbText"),"Мой текст");
    const typing = await delay("#fbTpl","feedback");
    await page.fill("#fbText","Новая правка");
    await typing();
    assert.equal(await page.inputValue("#fbText"),"Новая правка");
    const same = await delay("#fbAi","feedback",draft);
    await close();
    await open(b);
    await page.click("#fbOpen");
    await page.fill("#fbText","Заново открытая карточка");
    await same();
    assert.equal(await page.inputValue("#fbText"),"Заново открытая карточка");
    await close();

    await open(a);
    await page.click("#fbOpen");
    const late = await delay("#fbAi","feedback",draft);
    const oral = await delay("#oralGen","oral",() => ({questions:[{q:"Чужой вопрос"}]}));
    await close();
    await open(b);
    await page.click("#fbOpen");
    await page.fill("#fbText","Исправьте чертёж.");
    await late();
    await oral();
    assert.doesNotMatch(await page.innerText("#oralBox"),/Чужой/);
    assert.equal(await page.inputValue("#fbText"),"Исправьте чертёж.");
    await page.click("#fbSave");
    await page.waitForSelector("#fbSave:enabled");
    assert.equal((await outcome(a)).feedback,"");
    assert.equal((await outcome(b)).feedback,"Исправьте чертёж.");
    const fresh = await delay("#fbAi","feedback",draft);
    await fresh();
    assert.equal(await page.inputValue("#fbText"),"Чужой черновик");
    assert.equal((await outcome(b)).feedback,"Исправьте чертёж.");
    await close();

    await page.click('[data-view="report"]');
    await page.check('[data-rep-check="'+b+'"]');
    await page.click("#fbPdf");
    await page.click(".ji-packet summary");
    const preview = await page.innerText(".ji-packet");
    assert.match(preview,/Вторая работа/);
    assert.match(preview,/Оценка: 4/);
    assert.match(preview,/Исправьте чертёж/);
    assert.doesNotMatch(preview,/Чужой|Первая работа/);
    assert.ok(await page.isDisabled("#jiSave"));
    assert.deepEqual(errors,[]);
  } finally {
    try {
      await page.evaluate(async ids => {
        for (const id of ids) await api("remove",{kind:"works",id});
      },ids);
    } finally {
      await page.close();
      fs.rmSync(dir,{recursive:true,force:true});
    }
  }
};
