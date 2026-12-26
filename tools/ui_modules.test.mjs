// Проверяются публичные контракты модулей. Контролы реальных окон и IPC
// проверяются в ui_smoke и excel_to_journal_e2e с настоящим Rust-ядром.
import assert from "node:assert/strict";
import {test} from "node:test";
import {xlCol, xlRef, xlPos, xlPreviewMerges} from "../ui/modules/checking/workbook-grid.mjs";
import {mdToHtml} from "../ui/modules/passive-markdown.mjs";
import {officeChart} from "../ui/modules/checking/office-charts.mjs";
import {svgBars, svgHBars, svgStacks, svgLines, svgGroupBars, svgHMulti, svgScatter} from "../ui/modules/journal/charts.mjs";

const escape = s => s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");

test("Excel: столбцы, границы экрана, скрытая строка и пересекающиеся объединения", () => {
  for (const [col, name] of [[0,"A"],[25,"Z"],[26,"AA"],[701,"ZZ"],[702,"AAA"]]) {
    assert.equal(xlCol(col), name);
    assert.deepEqual(xlPos(xlRef(col, 15)), {c:col,r:15});
  }
  const {spans,covered} = xlPreviewMerges(["B2:D4","C2:E3","A3:B4","F1:G2"], 3, 5, {3:0});
  assert.deepEqual(spans, {B2:{cs:2,rs:2}});
  assert.equal(covered.length, 15);
  assert.deepEqual([...covered.slice(3, 9)], [0,1,2,0,2,2]);
});

test("Markdown документа: экранированный текст, конец списка и незакрытый блок кода", () => {
  assert.equal(mdToHtml("# Заголовок\n- **вывод**\n- <пример>\n\n```\nx < 2", escape),
    "<h2>Заголовок</h2><ul><li><b>вывод</b></li><li>&lt;пример&gt;</li></ul><pre><code>x &lt; 2</code></pre>");
});

test("Описание релиза: обычные маркеры старых клиентов, разметка и пассивные изображения", () => {
  const notes = "• Для старой версии\n- **Для новой.** <b>Текст</b>\n\n1. [Страница](https://example.invalid)\n2. ![Иллюстрация](image.png)";
  assert.equal(mdToHtml(notes, escape, 4096), "<ul><li>Для старой версии</li><li><b>Для новой.</b> &lt;b&gt;Текст&lt;/b&gt;</li></ul><ol><li><u>Страница</u></li><li><u>Иллюстрация</u></li></ol>");
  const long = "<пример> [" + "данные".repeat(900);
  assert.equal(mdToHtml(long, escape, 4096), "<p>" + escape(long) + "</p>");
});

test("График Office: отсутствие значения не сдвигает подпись следующей точки", () => {
  const ch = {type:"line",title:"A < B",series:[{name:"ПР",cats:["1","2","3"],vals:[2,null,4.5]}]};
  const svg = officeChart(ch, 520, 300, escape);
  assert.match(svg,/A &lt; B/);
  assert.deepEqual([...svg.matchAll(/<circle[^>]*><title>(.*?)<\/title>/g)].map(m=>m[1]),["ПР: 2","ПР: 4,5"]);
  assert.match(officeChart({type:"bar",series:[]}, 520, 300, escape),/dv-noimg/);
});

test("Графики журнала: пустая оценка не становится нулём, линия имеет разрыв", () => {
  const rows = [{label:"А < Б",value:null},{label:"ПР 2",value:0}];
  const series = [{name:"Средняя",color:"#123456",values:[2,null,5]}];
  const stack = svgStacks([{label:"Тема",parts:[[1,"#333","Есть"],[1,"#eee","Нет"]]}]);
  const chart = svgLines(["1","2","3"],series);
  assert.match(chart, /<path d="M[^"]* M/);
  const hbars = svgHBars(rows);
  assert.match(hbars,/А &lt; Б/);
  assert.match(hbars,/>—<\/text>/);
  assert.equal((hbars.match(/<rect /g)||[]).length,1);
  for (const svg of [chart,hbars,stack,svgBars(rows),svgGroupBars(["1","2","3"],series),
    svgHMulti([{label:"Группа",values:[3,null,5]}],series),
    svgScatter([{x:80,y:3.5,label:"Студент"}],{xunit:" %"})]) {
    assert.match(svg,/^<svg /);
    assert.doesNotMatch(svg,/NaN|undefined/);
  }
});
