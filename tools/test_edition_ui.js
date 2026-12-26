"use strict";

// Без npm и сети: проверка физического содержимого каталога для Tauri.
// Поведение кнопок в браузере проверяет tools/specialized_smoke.js.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const vm = require("node:vm");
const {execFileSync} = require("node:child_process");
const {pathToFileURL} = require("node:url");
const {prepare,select} = require("./prepare_edition_ui");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(),"proverka-ui-"));
const dist = path.join(tmp,"edition-ui");
const ui = path.resolve(__dirname,"../ui");
const read = (dir,name) => fs.readFileSync(path.join(dir,name),"utf8");
const inventory = dir => fs.readdirSync(dir,{recursive:true})
  .filter(name=>fs.statSync(path.join(dir,name)).isFile())
  .map(name=>name.split(path.sep).join("/")).sort();
const size = dir => inventory(dir).reduce((n,name)=>n+fs.statSync(path.join(dir,name)).size,0);

const checking = {
  files:["chat-preview-host.js","modules/checking/ppt-geometry.mjs","modules/checking/ppt-presets.mjs","modules/checking/document-workspace.mjs","modules/checking/office-renderer.mjs","modules/checking/office-charts.mjs","modules/checking/word-edits.mjs","modules/checking/workbook-grid.mjs","modules/checking/picture-gallery.mjs","chat.html","chat.js","chat.css","chat-appearance.js","chat-markdown.js","chat-sounds.js","chat-dictation.js","blind-review.js","review-filters.js","free-rubric.js","review-modes.css","sound-studio.js",
    "evidence-workspace.js","evidence-workspace.css","excel-review.js","excel-review.css",
    "access-preview.js","access-preview.css","drawio-preview.js","drawio-preview.css","legacy-office.js","legacy-office.css","check-safety.js","check-safety.css",
    "vendor/pdf-lib.min.js","vendor/pdf-lib.LICENSE.md"],
  views:["tasks","works","model","check","report","mcplog"],
  source:["function openWork(","function openDocView(","function renderQueue(","function renderRunBtn(",
    'api("test_provider"', 'api("moodle_import"', 'api("intake_plan"', 'api("feedback_packet"',
    'id="reportGrades"', 'id="wRoster"', 'id="sPerf"', 'id="sSubjects"', 'id="sMws"', 'part("keys",', 'part("session",'],
  css:[".prov-model {", ".q-item {", ".dv-veil .dv-modal {"]
};
const journal = {
  files:["modules/journal/charts.mjs","journal-preview.js","attestation.js","attestation.css"],
  views:["journal"],
  source:["function renderJournal(","function openJournalStats(","function openPracticeChart(","function exportJournal(",
    'api("journal_preview"', 'api("journal_export"', 'id="jAttestation"', 'id="jImp"', 'part("journal",'],
  css:[".jt th {", ".cal-grid {", ".practice-chart {"]
};
function inspect(edition,present,absent) {
  const built=prepare(edition,dist);
  const names=inventory(dist);
  assert.equal(size(dist),built.bytes);
  assert.equal(names.length,built.files);
  assert.ok(built.bytes<size(ui));
  const html=read(dist,"index.html");
  assert.match(html, /<script src="modules\/start\.mjs" type="module"><\/script>/);
  const entry=read(dist,"modules/start.mjs");
  const other=edition==="checking" ? "journal" : "checking";
  assert.ok(entry.includes('"./'+edition+'/'),edition+": нет импорта своего модуля");
  assert.ok(!entry.includes('"./'+other+'/'),edition+": импорт чужой редакции");
  assert.ok(!names.some(n=>n.startsWith("modules/"+other+"/")),edition+": остались ES-модули чужой редакции");
  assert.ok(!html.includes('id="docsBtn"'),edition+": документация осталась на главном экране");
  assert.ok(read(dist,"app.js").includes('id="docsBtn"'),edition+": кнопка документации не попала в сборку");
  if(edition==="checking") {
    const chat=read(dist,"chat.html");
    for (const [,name] of chat.matchAll(/<(?:script src|link rel="stylesheet" href)="([^"]+)"/g)) assert.ok(names.includes(name),edition+": нет файла из chat.html "+name);
  } else {
    assert.ok(!names.some(n=>/^chat(?:[.-]|$)/i.test(n)), "journal: ресурсы чата попали в пакет");
  }
  // Свежий процесс: проверяется реальный граф ES-импортов после каждой
  // пересборки. Синтаксической проверки или поиска ссылки в HTML недостаточно.
  execFileSync(process.execPath, ["--input-type=module", "-e", `
    import assert from "node:assert/strict";
    let starts = 0;
    globalThis.startApp = features => {
      starts++;
      assert.deepEqual(Object.keys(features), process.argv[1] === "journal" ? ["showFirstRun","mdToHtml","journalCharts"] : ["showFirstRun","mdToHtml","createDocumentWorkspace"]);
    };
    await import(process.argv[2]);
    assert.equal(starts, 1);
  `, edition, pathToFileURL(path.join(dist,"modules/start.mjs")).href]);
  const script=names.filter(s=>(!s.includes("/") && s.endsWith(".js")) || s.endsWith(".mjs")).map(s=>read(dist,s)).join("\n");
  const css=names.filter(s=>s.endsWith(".css")).map(s=>read(dist,s)).join("\n");
  assert.doesNotMatch(html+script+css,/@edition|@end|@fixed|set_app_mode|id="sMode"|id="toJournal"|id="jAdd"|function transferGrades\(|finish_checkpoint|moodle_ws_grades|moodle_ws_push/);
  assert.deepEqual([...html.matchAll(/data-view="(\w+)"/g)].map(m=>m[1]),present.views);
  assert.deepEqual([...script.matchAll(/VIEWS\.(\w+)\s*=\s*(?![=>])/g)].map(m=>m[1]).sort(),[...present.views].sort());
  for(const file of [...present.files,"modules/passive-markdown.mjs","app.js","app-modes.js","batch.js","vendor/pdf.min.js","vendor/pdf.worker.min.js"])
    assert.ok(names.includes(file),edition+": нет "+file);
  for(const file of absent.files) assert.ok(!names.includes(file),edition+": лишний "+file);
  for(const [,name] of html.matchAll(/(?:src|href)="([^"]+)"/g))
    assert.ok(names.includes(name),edition+": нет файла из index.html "+name);
  for(const key of [...present.source,'function editRoster(','api("learning_save"','function readSyllabus(','function semesterChoices('])
    assert.ok(script.includes(key),edition+": нет кода "+key);
  for(const key of absent.source) assert.ok(!script.includes(key),edition+": остался код "+key);
  for(const key of [...present.css,".modal-veil {",".modal-head {",".spinner {",".tp-table {",".bk-list {"])
    assert.ok(css.includes(key),edition+": нет стиля "+key);
  for(const key of absent.css) assert.ok(!css.includes(key),edition+": остался стиль "+key);
  const modules=vm.runInNewContext(read(dist,"app-modes.js")+"\nAppModules;",{
    settings:()=>({app_mode:"full"}), S:{state:{tasks:[],works:[]}},
    VIEWS:Object.fromEntries([...present.views,...absent.views].map(view=>[view,true]))
  });
  assert.equal(modules.full(),false);
  assert.equal(modules.home(),present.views[0]);
  assert.match(modules.section(),/установите полную версию/);
  assert.doesNotMatch(modules.section(),/<select|<button/);
  for (const view of present.views) assert.ok(modules.allowed(view));
  for (const view of absent.views) assert.ok(!modules.allowed(view));
  console.log(built);
  return names.map(name=>fs.readFileSync(path.join(dist,name)));
}
try {
  assert.throws(()=>prepare("full",dist));
  const userDir = path.join(tmp,"unrelated");
  fs.mkdirSync(userDir);
  fs.writeFileSync(path.join(userDir,"index.html"),"original");
  assert.throws(()=>prepare("checking",userDir));
  assert.equal(read(userDir,"index.html"),"original");
  assert.throws(()=>select("/* @edition checking */", "checking","bad"));
  assert.throws(()=>select("<!-- @end -->", "journal","bad"));
  assert.throws(()=>select("/* @edition other */\n/* @end */", "journal","bad"));
  const initial=inspect("checking",checking,journal);
  inspect("journal",journal,checking);
  assert.deepEqual(inspect("checking",checking,journal),initial);
  for(const file of ["drawio-preview.js","drawio-preview.css","legacy-office.js","legacy-office.css"]) {
    assert.ok(inventory(ui).includes(file),"full: нет "+file);
    assert.ok(read(ui,"index.html").includes('"'+file+'"'),"full: не подключён "+file);
  }
  for(const name of ["ppt-geometry.mjs","ppt-presets.mjs"]){
    assert.ok(inventory(ui).includes("modules/checking/"+name),"full: нет "+name);
  }
  assert.ok(read(ui,"modules/checking/office-renderer.mjs").includes("./ppt-geometry.mjs"));
  assert.ok(read(ui,"modules/checking/ppt-geometry.mjs").includes("./ppt-presets.mjs"));
  assert.ok(read(ui,"modules/checking/ppt-presets.mjs").includes("Apache License"));
  console.log({full:size(ui)});
} finally {
  fs.rmSync(tmp,{recursive:true,force:true});
}
