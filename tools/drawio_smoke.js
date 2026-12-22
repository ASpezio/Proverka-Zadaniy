// Проверяет импорт настоящих файлов и то, что уходит на проверку, а не только парсер.
// cargo build --release --manifest-path tools/devserver/Cargo.toml && node tools/drawio_smoke.js
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const http = require("node:http");
const os = require("node:os");
const path = require("node:path");
const zlib = require("node:zlib");
const {once} = require("node:events");
const {chromium} = require("playwright");
const testServers = require("./audit_smoke_server");

const raw = fs.readFileSync(path.join(__dirname, "fixtures", "drawio", "algorithm.drawio"), "utf8");
// diagrams.net compresses the URI-encoded mxGraphModel of *each page*, not the whole file.
// Convention: https://github.com/jgraph/drawio/wiki/File-Format
function compressed(xml) {
  return xml.replace(' compressed="false"', "").replace(/<mxGraphModel\b[^>]*>[\s\S]*?<\/mxGraphModel>/gu,
    model => zlib.deflateRawSync(Buffer.from(encodeURIComponent(model), "ascii")).toString("base64"));
}

function mockGrader(calls) {
  return http.createServer(async (req, res) => {
    res.setHeader("Content-Type","application/json");
    res.setHeader("Connection","close");
    if (req.method !== "POST") return res.end('{"data":[]}');
    let body = "";
    req.setEncoding("utf8");
    for await (const chunk of req) body += chunk;
    calls.push(JSON.parse(body));
    const result = {grade:5,completeness:100,summary:"Схема проверена.",tasks:[{n:"1",status:"верно",comment:"Проверено"}],
      ai_detected:false,ai_confidence:0,ai_evidence:[],errors:[],rubric:[],variant:""};
    res.end(JSON.stringify({choices:[{finish_reason:"stop", message:{role:"assistant",content:JSON.stringify(result)}}]}));
  });
}

function checkPrompt(text) {
  for (const label of ["Условие задания", "Принять заявку", "Этап: ввод", "Есть ответ?", "Передать номер", "Записать в журнал", "Выдать квитанцию"]) {
    assert.ok(text.includes(label), "В запросе модели нет: " + label);
  }
  const source = /(#\d+) \([^)]*\): Принять заявку/u.exec(text)?.[1];
  const target = /(#\d+) \([^)]*\): Есть ответ\?/u.exec(text)?.[1];
  // The semantic description carries IDs and, when available, short endpoint labels.
  const connection = source && target && new RegExp(source+" «Принять заявку[^»]*» → "+target+" «Есть ответ\\?»:\\s*Передать номер", "u");
  assert.ok(connection && connection.test(text),
    "Модели нужны не только подписи, но и направление между соответствующими вершинами");
  assert.doesNotMatch(text, /<mxGraphModel\b|<mxCell\b|&lt;b&gt;Принять/u,
    "Вместо содержания в запрос попала сериализация diagrams.net");
}

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-drawio-"));
  function write(name, data) {
    const file = path.join(temp,name);
    fs.writeFileSync(file,data);
    return file;
  }
  const task = write("ПР1.drawio", raw.replace("Принять заявку", "Условие задания"));
  const work = write("ПР1 Лесовиков Мирон.drawio", compressed(raw));
  const attachment = write("Приложение.drawio", raw.replace("Записать в журнал", "Выдать квитанцию"));
  const twin = write("Несжатый образец.drawio", raw);
  const calls = [], errors = [];
  const fake = mockGrader(calls), servers = testServers();
  let browser;
  try {
    fake.listen(0,"127.0.0.1");
    await once(fake,"listening");
    const {base,api} = await servers.server(path.join(temp,"профиль"));
    const providers = [{id:"test",kind:"openai",name:"Тест",model:"drawio-test",
      base_url:"http://127.0.0.1:" + fake.address().port + "/v1",retries:0}];
    await api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},providers,active_provider:"test",
      sound:false,animations:false,cache_results:false,concurrency:1,double_check:{enabled:false}}});

    const a = await api("doc_view",{path:work}), b = await api("doc_view",{path:twin});
    assert.equal(a.kind,"drawio");
    assert.equal(a.editable,false,"Просмотр не должен перезаписать оригинал");
    assert.deepEqual(a.pages,b.pages,"Сжатая и обычная версии одной схемы различаются");
    assert.deepEqual(a.pages.map(x=>x.name), ["Основной алгоритм","Результат"]);
    const first = a.pages[0];
    const input = first.nodes.find(n=>n.id==="input");
    assert.ok(input?.label.includes("Принять заявку") && input.label.includes("Этап: ввод"),"Текст object + HTML");
    assert.doesNotMatch(input.label,/<\/?b>|<br\s*\/?>/iu);
    assert.deepEqual([input.x,input.y,input.w,input.h],[40,60,160,65]);
    assert.equal(first.nodes.find(n=>n.id==="decision")?.shape,"diamond");
    const edge = first.edges.find(e=>e.id==="route");
    assert.deepEqual([edge?.source,edge?.target,edge?.label],["input","decision","Передать номер"]);
    assert.ok(edge.points.some(p=>p.x===240 && p.y===92),"Пропущен поворот соединителя");
    assert.equal(a.pages[1].nodes[0].label,"Записать в журнал");

    // Некорректный архив страницы, запрещённый DTD (без сущностей) и предел входа:
    // отрицательные контроли без внешних ресурсов и без сильно сжатых данных.
    const rejected = [
      write("Сломанная страница.drawio",'<mxfile><diagram name="Страница">not-a-page!</diagram></mxfile>'),
      write("Недопустимый DTD.drawio",'<!DOCTYPE mxfile><mxfile><diagram><mxGraphModel><root/></mxGraphModel></diagram></mxfile>'),
      write("Слишком большой.drawio", raw + " ".repeat(8*1024*1024+1 - Buffer.byteLength(raw))),
    ];
    for (const file of rejected) {
      await assert.rejects(api("doc_view",{path:file}), /draw\.?io/iu, path.basename(file));
      const state = await api("add_paths",{kind:"works",paths:[file],group:"Проба",free_check:true});
      assert.equal(state.added_ids.length,0,"Нечитаемая работа попала в очередь: "+path.basename(file));
      assert.ok(state.errors.length,"Нет причины отказа при импорте");
    }
    const group="Схемы-1";
    const params={group,names:["Лесовиков Мирон"]};
    const plan=await api("operation_preview",{target:"journal_roster",params});
    await api("operation_apply",{target:"journal_roster",params,revision:plan.revision});
    browser = await chromium.launch({executablePath:process.env.CHROMIUM || process.env.PV_CHROMIUM || undefined});
    const page = await browser.newPage({viewport:{width:720,height:760},reducedMotion:"reduce"});
    page.setDefaultTimeout(15000);
    page.on("pageerror", e=>errors.push(e.message));
    await page.goto(base);
    await page.locator("#app .page-head").waitFor();
    async function pick(kind, file) {
      page.once("dialog", dialog=>dialog.accept(file));
      await page.locator('[data-pick="'+kind+'"][data-dir="0"]').click();
    }
    await page.click('[data-view="tasks"]');
    await pick("tasks", task);
    await page.waitForFunction(()=>S.state.tasks.length===1 && S.state.sets.length===1);
    const set = (await api("state")).sets[0].id;
    const taskOpener = page.locator('[data-view-doc]').first();
    await taskOpener.click();
    const taskView = page.getByRole("dialog",{name:path.basename(task)});
    await taskView.locator(".drawio-stage svg").waitFor();
    assert.match(await taskView.locator(".drawio-stage svg").textContent(),/Условие задания/u);
    await page.keyboard.press("Escape");
    await taskView.waitFor({state:"detached"});

    const companion = write("ПР1 Лесовиков Мирон Пояснение.rtf",
      String.raw`{\rtf1\ansi This is the explanation for the accompanying diagram.}`);
    const autoPlan = await api("intake_plan",{kind:"works",paths:[companion,work],group,code:set});
    assert.equal(autoPlan.rows.length,2);
    assert.deepEqual(autoPlan.rows.map(row=>row.kind).sort(), ["drawio","word"]);
    assert.ok(autoPlan.rows.every(row=>row.warnings.length===0),JSON.stringify(autoPlan.rows));
    assert.equal(autoPlan.rows[0].bundle, autoPlan.rows[1].bundle, "Подтверждённые RTF + схема должны предлагаться одним комплектом");
    await page.click('[data-view="works"]');
    await page.selectOption("#addGroup", group);
    await page.selectOption("#addAssignment", set);
    await pick("works", work);
    await page.waitForFunction(()=>S.state.works.length===1);
    const id = (await api("state")).works[0].id;
    const opener = page.locator('tr[data-id="'+id+'"] [data-view-doc]');
    await opener.click();
    const modal = page.getByRole("dialog",{name:path.basename(work)});
    await modal.locator(".drawio-stage svg").waitFor();
    assert.match(await modal.locator(".drawio-stage svg").textContent(),/Принять заявку/u);
    assert.match(await modal.locator(".drawio-stage svg").textContent(),/Передать номер/u);
    await modal.locator("select.drawio-pages").selectOption({label:"Результат"});
    assert.match(await modal.locator(".drawio-stage svg").textContent(),/Записать в журнал/u);
    assert.doesNotMatch(await modal.locator(".drawio-stage svg").textContent(),/Принять заявку/u);
    const zoom = modal.locator(".drawio-zoom");
    const initial = await zoom.textContent();
    await modal.locator('[data-drawio="zoom-in"]').click();
    assert.notEqual(await zoom.textContent(),initial);
    await modal.locator('[data-drawio="fit"]').click();
    assert.equal(await zoom.textContent(),initial);
    await page.keyboard.press("Escape");
    await modal.waitFor({state:"detached"});
    assert.equal(await opener.evaluate(el=>el===document.activeElement),true);

    const extra = await api("add_paths",{kind:"works",paths:[attachment],group,code:set});
    assert.equal(extra.added_ids.length,1);
    const combined = await api("merge_works",{ids:[id,extra.added_ids[0]]});
    assert.equal(combined.works.length,1);
    assert.ok(combined.works[0].source_paths.includes(attachment));
    checkPrompt((await api("prompt_preview",{id})).user);

    await page.reload();
    await page.click('[data-view="check"]');
    await page.click("#runBtn");
    await page.waitForFunction(()=>!S.run.running && works().length===1 && works()[0].outcome.status==="done");
    const actual = calls.find(call=>call.model==="drawio-test" && Array.isArray(call.messages));
    assert.ok(actual,"Нет фактически отправленного запроса к локальному тестовому провайдеру");
    checkPrompt(actual.messages.filter(m=>m.role==="user").map(m=>m.content).join("\n"));
    await page.locator('.q-item[data-id="'+id+'"] .q-name').click();
    await page.locator("#drawer.on #wkFile").selectOption("1");
    await page.locator("#drawer .drawio-stage svg").waitFor();
    await page.locator("#drawer .drawio-pages").selectOption({label:"Результат"});
    assert.match(await page.locator("#drawer .drawio-stage svg").textContent(),/Выдать квитанцию/u);
    assert.deepEqual(errors,[]);
    console.log("Draw.io OK: raw + compressed, две страницы, связи, ограничения, UI задания/работы, масштаб, Escape, комплект и запрос к модели");
  } finally {
    await browser?.close();
    await servers.close();
    if (fake.listening) await new Promise(resolve=>fake.close(resolve));
    fs.rmSync(temp,{recursive:true,force:true});
  }
})().catch(err=>{console.error(err);process.exitCode=1;});
