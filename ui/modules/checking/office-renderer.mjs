import {pptGeometry,pptTextBounds} from "./ppt-geometry.mjs";
import {officeChart} from "./office-charts.mjs";
import {dvOrig, dvParaEdits} from "./word-edits.mjs";
// Word, Excel и PowerPoint: рисование документа и сбор только изменённых абзацев.
// Не читает файлы и не вызывает IPC: получает модель данных, DOM и функции экранирования.
export function createOfficeRenderer({ $, $$, trimText, esc }) {
  // ---------------------------------------------------------------- просмотр и правка документов
  // Word, Excel и PowerPoint открываются прямо в приложении: оформление, таблицы, картинки,
  // скрытый текст; правка текста абзацев и ячеек. В файл вписываются только изменённые
  // абзацы и ячейки — остальное (стили, колонтитулы, ловушки) не трогается.

  // Значения из документов допускаются в CSS только в ожидаемом формате.
  const dvColor = (value) => typeof value === "string" && /^#[0-9a-f]{6}(?:[0-9a-f]{2})?$/i.test(value) ? value : "";
  const dvAlign = (value) => ["left", "right", "center", "justify"].includes(value) ? value : "";

  function dvText(t) {
    return esc(t).replace(/\n/g, "<br>");
  }

  /** SmartArt: блоки по уровням (как схема), текст — из данных SmartArt. */
  function dvSmartHtml(sm) {
    const items = sm?.items || [];
    if (!items.length) return `<span class="dv-noimg">SmartArt</span>`;
    return `<span class="dv-smart" contenteditable="false" title="Рисунок SmartArt (текст можно поправить в Word)">${items.map((x) => `<span class="dv-sm-node" style="margin-left:${Math.min(x.d, 6) * 22}px" data-d="${x.d}">${esc(x.t)}</span>`).join("")}</span>`;
  }

  /** Контур фигуры Word (preset geometry) в SVG-пути по размеру w×h. */
  function dvGeom(k, w, h) {
    const r = (x) => Math.round(x * 10) / 10;
    const P = (pts) => `<path d="M${pts.map((p) => `${r(p[0])},${r(p[1])}`).join(" L")} Z"/>`;
    const hw = Math.min(w, h) / 2;
    switch (k) {
      case "ellipse": case "flowChartConnector": return `<ellipse cx="${r(w / 2)}" cy="${r(h / 2)}" rx="${r(w / 2)}" ry="${r(h / 2)}"/>`;
      case "roundRect": case "flowChartAlternateProcess": case "snipRoundRect": case "round2SameRect": return `<rect width="${r(w)}" height="${r(h)}" rx="${r(Math.min(w, h) * 0.1667)}"/>`;
      case "flowChartTerminator": return `<rect width="${r(w)}" height="${r(h)}" rx="${r(h / 2)}"/>`;
      case "triangle": case "flowChartExtract": return P([[w / 2, 0], [w, h], [0, h]]);
      case "flowChartMerge": return P([[0, 0], [w, 0], [w / 2, h]]);
      case "rtTriangle": return P([[0, 0], [0, h], [w, h]]);
      case "diamond": case "flowChartDecision": return P([[w / 2, 0], [w, h / 2], [w / 2, h], [0, h / 2]]);
      case "parallelogram": case "flowChartInputOutput": return P([[w * 0.2, 0], [w, 0], [w * 0.8, h], [0, h]]);
      case "trapezoid": case "flowChartManualOperation": return P([[0, 0], [w, 0], [w * 0.8, h], [w * 0.2, h]]);
      case "hexagon": case "flowChartPreparation": return P([[w * 0.2, 0], [w * 0.8, 0], [w, h / 2], [w * 0.8, h], [w * 0.2, h], [0, h / 2]]);
      case "octagon": return P([[w * 0.29, 0], [w * 0.71, 0], [w, h * 0.29], [w, h * 0.71], [w * 0.71, h], [w * 0.29, h], [0, h * 0.71], [0, h * 0.29]]);
      case "pentagon": case "homePlate": return P([[0, 0], [w - hw, 0], [w, h / 2], [w - hw, h], [0, h]]);
      case "chevron": return P([[0, 0], [w - hw, 0], [w, h / 2], [w - hw, h], [0, h], [hw, h / 2]]);
      case "rightArrow": return P([[0, h * 0.25], [w - hw, h * 0.25], [w - hw, 0], [w, h / 2], [w - hw, h], [w - hw, h * 0.75], [0, h * 0.75]]);
      case "leftArrow": return P([[w, h * 0.25], [hw, h * 0.25], [hw, 0], [0, h / 2], [hw, h], [hw, h * 0.75], [w, h * 0.75]]);
      case "upArrow": return P([[w * 0.25, h], [w * 0.25, hw], [0, hw], [w / 2, 0], [w, hw], [w * 0.75, hw], [w * 0.75, h]]);
      case "downArrow": return P([[w * 0.25, 0], [w * 0.75, 0], [w * 0.75, h - hw], [w, h - hw], [w / 2, h], [0, h - hw], [w * 0.25, h - hw]]);
      case "leftRightArrow": return P([[0, h / 2], [hw, 0], [hw, h * 0.25], [w - hw, h * 0.25], [w - hw, 0], [w, h / 2], [w - hw, h], [w - hw, h * 0.75], [hw, h * 0.75], [hw, h]]);
      case "flowChartDocument": return `<path d="M0,0 H${r(w)} V${r(h * 0.83)} C${r(w * 0.75)},${r(h * 0.66)} ${r(w * 0.5)},${r(h * 1.1)} 0,${r(h * 0.9)} Z"/>`;
      case "flowChartPredefinedProcess": return `<rect width="${r(w)}" height="${r(h)}"/><path d="M${r(w * 0.12)},0 V${r(h)} M${r(w * 0.88)},0 V${r(h)}" fill="none"/>`;
      case "can": case "flowChartMagneticDisk": { const e = Math.min(h * 0.15, w * 0.25); return `<path d="M0,${r(e)} A${r(w / 2)},${r(e)} 0 0 1 ${r(w)},${r(e)} V${r(h - e)} A${r(w / 2)},${r(e)} 0 0 1 0,${r(h - e)} Z"/><path d="M0,${r(e)} A${r(w / 2)},${r(e)} 0 0 0 ${r(w)},${r(e)}" fill="none"/>`; }
      case "star5": { const pts = []; for (let i = 0; i < 10; i++) { const a = -Math.PI / 2 + (i * Math.PI) / 5, k2 = i % 2 ? 0.4 : 1; pts.push([w / 2 + (w / 2) * k2 * Math.cos(a), h / 2 + (h / 2) * k2 * Math.sin(a)]); } return P(pts); }
      default: return `<rect width="${r(w)}" height="${r(h)}"/>`;
    }
  }

  let DV_SH_ID = 0;
  /** Рисунок из фигур Word (схема, надписи, линии, группа) — блок w×h, фигуры внутри по координатам. */
  function dvShapesHtml(sh, scale = 1) {
    const W = Math.max(1, sh.w || 1), H = Math.max(1, sh.h || 1);
    const items = (sh.items || []).map((it) => {
      const w = Math.max(0, it.w), h = Math.max(0, it.h);
      const tf = [it.rot ? `rotate(${it.rot}deg)` : "", it.fh ? "scaleX(-1)" : "", it.fv ? "scaleY(-1)" : ""].filter(Boolean).join(" ");
      const box = `left:${it.x}px;top:${it.y}px;width:${w}px;height:${h}px${tf ? `;transform:${tf}` : ""}`;
      if (it.k === "img") return `<img class="dv-sh" style="${box}" src="${esc(it.src)}" alt="">`;
      const sw = it.stroke ? Math.max(0.5, it.sw || 1) : 0;
      const dash = it.dash ? ` stroke-dasharray="${/dot/i.test(it.dash) ? `${sw} ${sw * 2}` : `${sw * 4} ${sw * 3}`}"` : "";
      let geo, defs = "";
      if (it.k === "line") {
        const id = `dvm${++DV_SH_ID}`;
        if (it.he) defs += `<marker id="${id}s" viewBox="0 0 10 10" refX="1" refY="5" markerWidth="5" markerHeight="5" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 Z" fill="${dvColor(it.stroke) || "#000"}"/></marker>`;
        if (it.te) defs += `<marker id="${id}e" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="5" markerHeight="5" orient="auto"><path d="M0,0 L10,5 L0,10 Z" fill="${dvColor(it.stroke) || "#000"}"/></marker>`;
        geo = `<line x1="0" y1="0" x2="${w}" y2="${h}"${it.he ? ` marker-start="url(#${id}s)"` : ""}${it.te ? ` marker-end="url(#${id}e)"` : ""}/>`;
      } else geo = dvGeom(it.k, w, h);
      const svg = it.fill || it.stroke ? `<svg class="dv-sh-g" width="${Math.max(w, 1)}" height="${Math.max(h, 1)}" overflow="visible">${defs ? `<defs>${defs}</defs>` : ""}<g fill="${it.k === "line" ? "none" : dvColor(it.fill) || "none"}" stroke="${dvColor(it.stroke) || "none"}" stroke-width="${sw}"${dash}>${geo}</g></svg>` : "";
      const pad = it.pad || [5, 10, 5, 10];
      const txt = it.txt?.length ? `<span class="dv-sh-t" style="padding:${pad.map((v) => `${v}px`).join(" ")};justify-content:${it.va === "ctr" ? "center" : it.va === "b" ? "flex-end" : "flex-start"};color:${dvColor(it.tc) || "#000"}">${it.txt.map((l) => `<span class="dv-sh-l" style="text-align:${l.jc === "center" ? "center" : l.jc === "right" || l.jc === "end" ? "right" : l.jc === "both" ? "justify" : "left"}${l.sz ? `;font-size:${(l.sz * 1.333 * scale).toFixed(1)}px` : ""}${l.color ? `;color:${dvColor(l.color)}` : ""}${l.b ? ";font-weight:700" : ""}${l.i ? ";font-style:italic" : ""}${l.u ? ";text-decoration:underline" : ""}">${esc(l.t) || "&nbsp;"}</span>`).join("")}</span>` : "";
      return `<span class="dv-sh" style="${box}">${svg}${txt}</span>`;
    }).join("");
    return `<span class="dv-shp" style="width:${W}px;height:${H}px">${items}</span>`;
  }

  /** Плавающие фигуры Word — на свои места относительно страницы и абзаца; текст под ними сдвигается вниз. */
  function dvPlaceFloats(page, M) {
    if (!page) return;
    const fl = $$(".dv-fl", page);
    if (!fl.length) return;
    $$("[data-flpad]", page).forEach((e) => { e.style.marginTop = ""; delete e.dataset.flpad; });
    const z = page.getBoundingClientRect().width / (page.offsetWidth || 1) || 1;
    const cs = getComputedStyle(page);
    const pl = parseFloat(cs.paddingLeft) || 0, pr = parseFloat(cs.paddingRight) || 0, pt = parseFloat(cs.paddingTop) || 0;
    const cw = page.clientWidth - pl - pr;
    const blockOf = (el) => el.closest(".dv-p, li, td, h1, h2, h3, h4") || el.parentElement;
    for (const f of fl) {
      const o = JSON.parse(f.dataset.fl || "{}"), box = f.firstElementChild;
      const w = box.offsetWidth, h = box.offsetHeight;
      const para = blockOf(f.parentElement || f);
      const prc = page.getBoundingClientRect();
      const top = (para.getBoundingClientRect().top - prc.top) / z;
      const x0 = o.hr === "page" ? 0 : pl, span = o.hr === "page" ? page.clientWidth : cw;
      let x = x0 + (o.x || 0);
      if (o.ha === "center") x = x0 + (span - w) / 2; else if (o.ha === "right" || o.ha === "outside") x = x0 + span - w; else if (o.ha === "left" || o.ha === "inside") x = x0;
      let y = top + (o.y || 0);
      if (o.vr === "page") y = o.y || 0; else if (o.vr === "margin" || o.vr === "topMargin") y = pt + (o.y || 0);
      f.style.left = `${Math.round(x)}px`; f.style.top = `${Math.round(y)}px`;
      if (o.behind) continue;
      // следующий абзац с текстом — ниже рисунка (в Word это делали пустые строки или разрыв страницы)
      let nb = para.closest("table") || para;
      for (nb = nb.nextElementSibling; nb && !trimText(nb.textContent) && !nb.querySelector("img, svg, table"); nb = nb.nextElementSibling);
      if (!nb) { page.style.paddingBottom = `${Math.max(parseFloat(cs.paddingBottom) || 0, y + h - page.clientHeight + 24)}px`; continue; }
      const nTop = (nb.getBoundingClientRect().top - page.getBoundingClientRect().top) / z;
      if (nTop < y + h + 6 && nTop > top) { nb.style.marginTop = `${Math.round(y + h + 6 - nTop + (parseFloat(getComputedStyle(nb).marginTop) || 0))}px`; nb.dataset.flpad = "1"; }
    }
  }

  function dvDrawWord(body, st, markDirty) {
    const M = st.M, w = M.page.w;
    if (st.wordPage?.model !== M || st.wordPage.paper.parentNode !== body) {
      body.innerHTML = `<div class="dv-paper"><div class="dv-page" style="width:${w}px;min-height:${Math.round(w * 1.414)}px;padding:56px ${M.page.mr}px 72px ${M.page.ml}px;${M.page.sz ? `font-size:${(M.page.sz * 1.333).toFixed(1)}px` : ""}">${dvBlocks(M.blocks) || `<p class="muted">Документ пустой.</p>`}</div></div>`;
      const page = $(".dv-page", body), paper = $(".dv-paper", body);
      if (M.page.font) page.style.fontFamily = `${JSON.stringify(M.page.font)}, 'Times New Roman', serif`;
      st.orig = dvOrig(page);
      const layout = () => {
        if (paper.parentNode !== body) return;
        page.style.paddingBottom = "72px";
        dvPlaceFloats(page, M);
        paper.style.height = `${page.offsetHeight * st.zoom}px`;
      };
      st.wordPage = { model: M, page, paper, layout };
      $$("img", page).forEach((im) => { if (!im.complete) im.addEventListener("load", layout, { once: true }); });
      document.fonts?.ready?.then(layout);
      page.addEventListener("input", () => { markDirty(); layout(); });
    }
    const { page, paper, layout } = st.wordPage;
    paper.style.width = `${w * st.zoom}px`;
    page.style.transform = `scale(${st.zoom})`;
    page.contentEditable = String(st.edit && !st.saving);
    page.spellcheck = st.edit;
    requestAnimationFrame(layout);
  }

  function dvRunHtml(r, pi, scale = 1) {
    if (r.shapes) {
      const inner = dvShapesHtml(r.shapes, scale);
      return r.float ? `<span class="dv-fl${r.float.behind ? " behind" : ""}" contenteditable="false" data-fl="${esc(JSON.stringify(r.float))}">${inner}</span>` : `<span class="dv-obj" contenteditable="false">${inner}</span>`;
    }
    if (r.chart) return `<span class="dv-obj" contenteditable="false">${officeChart(r.chart, r.w ? Math.round(r.w * scale) : 520, r.h ? Math.round(r.h * scale) : 300, esc)}</span>`;
    if (r.smart) return dvSmartHtml(r.smart);
    if (r.img) {
      const w = Math.min(r.img.w || 200, 2000), h = r.img.h || "";
      return r.img.src ? `<img src="${esc(r.img.src)}" alt="" style="width:${w}px;${h ? `height:${h}px;` : ""}max-width:100%;height:auto">` : `<span class="dv-noimg" contenteditable="false">рисунок ${esc(r.img.name || "")}</span>`;
    }
    let s = dvText(r.t || "");
    if (r.s) s = `<s>${s}</s>`;
    if (r.u) s = `<u>${s}</u>`;
    if (r.i) s = `<i>${s}</i>`;
    if (r.b) s = `<b>${s}</b>`;
    const css = [];
    if (r.font && /^[\p{L}\p{N} _.-]{1,96}$/u.test(r.font)) css.push(`font-family:'${r.font}',Calibri,Carlito,sans-serif`);
    if (r.color && !r.hidden) css.push(`color:${dvColor(r.color)}`);
    if (r.sz && !r.hidden) css.push(`font-size:${(r.sz * 1.333 * scale).toFixed(1)}px`);
    if (r.bg) css.push(`background:${dvColor(r.bg)}`);
    if (r.hl && r.hl !== "none") css.push(`background:${({ yellow: "#fff59d", green: "#c8f7c5", cyan: "#b2ebf2", magenta: "#f8bbd0", blue: "#bbdefb", red: "#ffcdd2", lightGray: "#e0e0e0", darkGray: "#9e9e9e" })[r.hl] || "#fff59d"}`);
    const cls = [r.hidden ? "dv-hid" : "", r.math ? "dv-math" : "", r.box ? "dv-box" : "", r.va === "superscript" ? "dv-sup" : r.va === "subscript" ? "dv-sub" : ""].filter(Boolean).join(" ");
    return `<span data-rp="${pi}:${r.r ?? -1}"${cls ? ` class="${cls}"` : ""}${css.length ? ` style="${css.join(";")}"` : ""}${r.hidden ? ` title="Скрытый текст (белый, крошечный или «скрытый»): студент его не видит"` : ""}>${s}</span>`;
  }

  function dvParaHtml(b, tag = "p", scale = 1) {
    const css = [];
    if (b.align) css.push(`text-align:${dvAlign(b.align)}`);
    if (b.ind) css.push(`margin-left:${b.ind}px`);
    if (b.first) css.push(`text-indent:${b.first}px`);
    const runs = (b.runs || []).map((r) => dvRunHtml(r, b.pi, scale)).join("");
    const li = b.list ? `<span class="dv-li" contenteditable="false">${esc(b.list)}</span>` : "";
    return `<${tag} class="dv-p${b.h ? ` dv-${b.h}` : ""}" data-pi="${b.pi}"${b.locked ? ` data-locked contenteditable="false" title="Абзац с рисунком, формулой, ссылкой или полем — правится только в Word"` : ""}${css.length ? ` style="${css.join(";")}"` : ""}>${li}${runs || "<br>"}</${tag}>`;
  }

  function dvBlocks(blocks) {
    return blocks.map((b) => (b.t === "tbl" ? dvTable(b) : dvParaHtml(b))).join("");
  }

  /** Рисунки, диаграммы и надписи листа Excel — поверх таблицы, по якорям ячеек (как в Excel). */
  /** Значения диаграммы по ссылкам на ячейки ('Лист'!$B$2:$B$5), когда файл не хранит их копию. */
  function dvChartFill(ch, sheets, cur) {
    const colN = (s) => [...s].reduce((a, c) => a * 26 + c.charCodeAt(0) - 64, 0);
    const colS = (n) => { let s = ""; while (n > 0) { const m = (n - 1) % 26; s = String.fromCharCode(65 + m) + s; n = Math.floor((n - 1) / 26); } return s; };
    const read = (f) => {
      const m = /^(?:'((?:[^']|'')+)'|([^!]+))?!?\$?([A-Z]{1,3})\$?(\d+)(?::\$?([A-Z]{1,3})\$?(\d+))?$/.exec(trimText(String(f || "")).replace(/^\(|\)$/g, ""));
      if (!m) return null;
      const name = m[1] ? m[1].replace(/''/g, "'") : m[2] || "";
      const sh = (name && sheets.find((x) => x.name === name)) || cur;
      if (!sh) return null;
      const c0 = colN(m[3]), r0 = +m[4], c1 = m[5] ? colN(m[5]) : c0, r1 = m[6] ? +m[6] : r0, out = [];
      for (let r = r0; r <= Math.min(r1, r0 + 500); r++) for (let c = c0; c <= Math.min(c1, c0 + 50); c++) out.push(sh.cells[colS(c) + r]?.v ?? "");
      return out;
    };
    for (const s of ch?.series || []) {
      if (!s.ref) continue;
      if (!s.vals.some((v) => v != null) && s.ref.vals) { const v = read(s.ref.vals); if (v) s.vals = v.map((x) => (x === "" || isNaN(+String(x).replace(",", ".")) ? null : +String(x).replace(",", "."))); }
      if (!s.cats.some((v) => v) && s.ref.cats) { const v = read(s.ref.cats); if (v) s.cats = v.map(String); }
      if (!s.name && s.ref.name) { const v = read(s.ref.name); if (v) s.name = v.join(" "); }
    }
    return ch;
  }

  function placeDrawings(sh, body, sheets = []) {
    const wrap = $(".dv-grid-wrap", body), table = $(".dv-grid", body);
    if (!wrap || !table || !sh.drawings?.length) return;
    const heads = $$("thead th", table);
    const colX = (c) => (heads[c + 1] ? heads[c + 1].offsetLeft : null);
    const rowY = (r) => { const th = $(`th[data-xr="${r + 1}"]`, table); return th ? th.closest("tr").offsetTop : null; };
    const layer = document.createElement("div");
    layer.className = "dv-draw";
    for (const d of sh.drawings) {
      const x0 = colX(d.from.c), y0 = rowY(d.from.r);
      if (x0 == null || y0 == null) continue;
      const x = x0 + (d.from.co || 0), y = y0 + (d.from.ro || 0);
      let w = d.ext?.w, h = d.ext?.h;
      if (d.to) { const x1 = colX(d.to.c), y1 = rowY(d.to.r); if (x1 != null) w = x1 + (d.to.co || 0) - x; if (y1 != null) h = y1 + (d.to.ro || 0) - y; }
      w = Math.max(40, w || 320); h = Math.max(30, h || 200);
      const el = document.createElement("div");
      el.className = `dv-dobj dv-d-${d.kind}`;
      el.style.cssText = `left:${x}px;top:${y}px;width:${w}px;height:${h}px`;
      el.innerHTML = d.kind === "img" ? (d.src ? `<img src="${esc(d.src)}" alt="${esc(d.name || "")}">` : `<span class="dv-noimg">рисунок ${esc(d.name || "")}</span>`)
        : d.kind === "chart" ? officeChart(dvChartFill(d.chart, sheets, sh), w, h, esc) : `<div class="dv-dtext">${esc(d.text || "")}</div>`;
      el.title = d.kind === "img" ? `Рисунок ${d.name || ""}` : d.kind === "chart" ? `Диаграмма${d.chart?.title ? ` «${d.chart.title}»` : ""}` : "Надпись";
      layer.appendChild(el);
    }
    // под надписями — щелчок по ячейке; рисунок можно спрятать двойным щелчком
    layer.addEventListener("dblclick", (e) => { const o = e.target.closest(".dv-dobj"); if (o) o.style.display = "none"; });
    table.parentNode.insertBefore(layer, table.nextSibling);
    if (sh.drawings.length) {
      const tabs = $(".dv-tabs", body);
      if (tabs && !$("#dvDrawToggle", body)) tabs.insertAdjacentHTML("beforeend", `<button class="dv-tab" id="dvDrawToggle" title="Показать или скрыть рисунки и диаграммы листа">Рисунки и диаграммы: ${sh.drawings.length}</button>`);
      $("#dvDrawToggle", body)?.addEventListener("click", () => layer.classList.toggle("off"));
    }
  }

  function dvTable(t) {
    // объединения по вертикали: «restart» + «cont» ниже → rowspan
    const rows = t.rows.map((r) => r.map((c) => ({ ...c, span: c.span || 1, rs: 1, skip: false })));
    const owner = {};
    rows.forEach((r, ri) => {
      let col = 0;
      for (const c of r) {
        if (c.vm === "cont" && owner[col]) { owner[col].rs++; c.skip = true; }
        else if (c.vm === "restart") owner[col] = c;
        else owner[col] = null;
        col += c.span;
      }
    });
    // столбцы — долями от суммы: таблица ужимается до ширины страницы, а не вылезает за поля
    const total = (t.cols || []).reduce((a, b) => a + b, 0);
    const cols = total ? t.cols.map((w) => `<col style="width:${(w / total * 100).toFixed(3)}%">`).join("") : "";
    const width = t.pct ? `${t.pct}%` : `${Math.round(t.w || total) || 0}px`;
    const css = [`width:${width === "0px" ? "100%" : width}`, "max-width:100%"];
    if (t.ind > 0) css.push(`margin-left:${t.ind}px`, `max-width:calc(100% - ${t.ind}px)`);
    return `<table class="dv-tbl" style="${css.join(";")}">${cols ? `<colgroup>${cols}</colgroup>` : ""}<tbody>${rows.map((r) => `<tr>${r.filter((c) => !c.skip).map((c) => `<td${c.span > 1 ? ` colspan="${c.span}"` : ""}${c.rs > 1 ? ` rowspan="${c.rs}"` : ""}${c.bg ? ` style="background:${dvColor(c.bg)}"` : ""}>${dvBlocks(c.blocks || []) || "<p class=\"dv-p\" data-pi=\"-1\"><br></p>"}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
  }

  function dvPptParas(paras, scale) {
    return (paras || []).map((p) => {
      const sz = p.sz || 18;
      const css = [`font-size:${(sz * scale).toFixed(1)}px`];
      if (p.align) css.push(`text-align:${dvAlign(p.align)}`);
      if (p.lvl) css.push(`margin-left:${(p.lvl * 24 * scale).toFixed(0)}px`);
      const runs = (p.runs || []).map((r) => dvRunHtml({ ...r, sz: r.sz ? r.sz * 0.75 : null }, p.pi, scale)).join("");
      const li = p.list ? `<span class="dv-li" contenteditable="false">${esc(p.list)}</span>` : "";
      return `<p class="dv-p" data-pi="${p.pi}"${p.locked ? ` data-locked contenteditable="false"` : ""} style="${css.join(";")}">${li}${runs || "<br>"}</p>`;
    }).join("");
  }

  // Градиент задаётся числами и шестизначными цветами. Строки CSS из файла не исполняются.
  const dvNum=(n,d=0)=>Number.isFinite(n)?n:d;
  function dvPaint(p){
    if (!p || p.none) return "";
    if (typeof p.image === "string" && /^data:image\/(?:png|jpeg|gif|bmp|webp|avif);base64,[A-Za-z0-9+/=]+$/.test(p.image)) return `url('${p.image}') center/100% 100% no-repeat`;
    const stops=(p.stops||[]).filter(s=>dvColor(s.color)).map(s=>`${dvColor(s.color)} ${dvNum(s.pos)}%`);
    if(stops.length>1) return p.radial?`radial-gradient(ellipse at center,${stops.join(",")})`:`linear-gradient(${(dvNum(p.angle)+90)%360}deg,${stops.join(",")})`;
    return dvColor(p.color);
  }

  function dvPptx(s,M,width){
    const scale=width/(M.wpt||960);
    const render=(sh,aw,ah)=>{
      const w=Math.max(0,aw*sh.w/100),h=Math.max(0,ah*sh.h/100);
      const transform=[sh.rot?`rotate(${dvNum(sh.rot)}deg)`:"",sh.flipH?"scaleX(-1)":"",sh.flipV?"scaleY(-1)":""].filter(Boolean).join(" ");
      const box=`left:${dvNum(sh.x)}%;top:${dvNum(sh.y)}%;width:${dvNum(sh.w)}%;height:${dvNum(sh.h)}%;${transform?`transform:${transform};`:""}`;
      if(sh.t==="group" || (sh.t==="smart" && sh.children?.length))return `<div class="dv-shape" style="${box}"${sh.t==="smart"?` role="img" aria-label="${esc(sh.objectText||"SmartArt")}"`:""}>${sh.children.map(c=>render(c,w,h)).join("")}</div>`;
      if(sh.t==="pic")return sh.src?`<img class="dv-shape" style="${box}object-fit:fill" src="${esc(sh.src)}" alt="Встроенный рисунок">`:`<div class="dv-shape dv-obj" style="${box}">Не удалось отобразить рисунок</div>`;
      if(sh.t==="chart") return `<div class="dv-shape dv-ppt-chart" title="Построено по сохранённым данным. Точные значения доступны в режиме «Текст слайда»." style="${box}" role="img" aria-label="${esc(sh.objectText||"Диаграмма")}">${officeChart(sh.chart,w/scale,h/scale,esc)}</div>`;
      if(sh.t==="smart" && sh.smart?.items?.length)return `<div class="dv-shape dv-ppt-structure" style="${box}" aria-label="Текст узлов SmartArt"><span class="dv-structure-label">SmartArt · только текст узлов</span>${sh.smart.items.map(n=>`<span class="dv-sm-node dv-outline-node" style="padding-inline-start:${Math.min(6,Math.max(0,dvNum(n.d)))*.65}em">${esc(n.t)}</span>`).join("")}</div>`;
      if(sh.t==="obj" || sh.t==="objectText") return `<div class="dv-shape dv-ppt-structure" style="${box}" aria-label="Сведения об объекте">${esc(sh.objectText||"Предпросмотр объекта недоступен")}</div>`;
      if(sh.t==="tbl"){
        const tw=(sh.cols||[]).reduce((a,b)=>a+b,0)||1;
        return `<div class="dv-shape" style="${box}"><table class="dv-tbl dv-ptbl"><colgroup>${(sh.cols||[]).map(c=>`<col style="width:${dvNum(c)/tw*100}%">`).join("")}</colgroup><tbody>${sh.rows.map(r=>`<tr>${r.filter(c=>!c.merged).map(c=>`<td colspan="${Math.max(1,dvNum(c.span,1))}" rowspan="${Math.max(1,dvNum(c.rspan,1))}" style="background:${dvColor(c.fill)}"><div class="dv-txt">${dvPptParas(c.paras,scale)}</div></td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
      }
      const css=[box],fill=dvPaint(sh.paint)||dvColor(sh.fill), line=dvColor(sh.line),sw=line?Math.max(.5,dvNum(sh.linePt,1)*scale):0;
      // A theme may declare a normal solid stroke and explicitly set its ends
      // to "none". These are equivalent to the defaults, not custom geometry.
      const geom=sh.geom||"rect", simple=["rect","ellipse"].includes(geom) && !sh.customGeom && (!sh.head || sh.head==="none") && (!sh.tail || sh.tail==="none") && (!sh.dash || sh.dash==="solid");
      let drawing="";
      if(simple){
        if(fill) css.push(`background:${fill}`);
        if(line) css.push(`border:${sw}px solid ${line}`);
        if(geom==="ellipse")css.push("border-radius:50%");
      }else if(fill||line){
        const paths=pptGeometry(sh,w,h);
        let defs="",paint=dvColor(sh.paint?.color)||dvColor(sh.fill)||"none";
        const id=`ppt${++DV_SH_ID}`;
        if(sh.paint?.stops?.length>1){
          const stops=sh.paint.stops.filter(st=>dvColor(st.color)).map(st=>`<stop offset="${dvNum(st.pos)}%" stop-color="${dvColor(st.color)}"/>`).join("");
          const rad=dvNum(sh.paint.angle)*Math.PI/180,dx=Math.cos(rad)/2,dy=Math.sin(rad)/2;
          defs=sh.paint.radial?`<radialGradient id="${id}">${stops}</radialGradient>`:`<linearGradient id="${id}" x1="${.5-dx}" y1="${.5-dy}" x2="${.5+dx}" y2="${.5+dy}">${stops}</linearGradient>`;
          paint=`url(#${id})`;
        }
        if(sh.paint?.image && fill.startsWith("url(")){
          const data=esc(sh.paint.image);
          defs+=`<pattern id="${id}img" width="1" height="1" patternContentUnits="objectBoundingBox"><image x="0" y="0" width="1" height="1" preserveAspectRatio="none" href="${data}"/></pattern>`;
          paint=`url(#${id}img)`;
        }
        let ends="";
        for(const [name,attr] of [["head","start"],["tail","end"]]){
          const tip=sh[name]; if(!line||!tip||tip==="none")continue;
          const arrowSize=s=>s==="sm"?2:s==="lg"?5:3;
          const el=tip==="stealth"?'<path d="M0 0 10 5 0 10 3 5Z"/>':tip==="oval"?'<circle cx="5" cy="5" r="4"/>':tip==="diamond"?'<path d="M0 5 5 0 10 5 5 10Z"/>':tip==="arrow"?'<path d="M0 0 10 5 0 10" fill="none" stroke-width="2"/>':'<path d="M0 0 10 5 0 10Z"/>';
          defs+=`<marker id="${id}${attr}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="${arrowSize(sh[name+"Length"])}" markerHeight="${arrowSize(sh[name+"Width"])}" preserveAspectRatio="none" orient="auto-start-reverse" fill="${line}" stroke="${line}">${el}</marker>`;
          ends+=` marker-${attr}="url(#${id}${attr})"`;
        }
        const dash=sh.dash && sh.dash!=="solid"?` stroke-dasharray="${sw*(/dot/i.test(sh.dash)?1:4)} ${sw*2}"`:"";
        drawing=paths?`<svg class="dv-ppt-path" aria-hidden="true" style="min-width:1px;min-height:1px" viewBox="0 0 ${Math.max(1,w)} ${Math.max(1,h)}" preserveAspectRatio="none"><defs>${defs}</defs>${paths.map(p=>`<path d="${p.d}" fill="${p.fill==="none"?"none":paint}" stroke="${p.stroke?line||"none":"none"}" stroke-width="${sw}"${dash}${ends}/>`).join("")}</svg>`:`<small class="dv-ppt-missing" title="Откройте оригинал для точной сверки">Контур недоступен: ${esc(geom)}</small>`;
      }
      const anchor=sh.anchor==="ctr"?"center":sh.anchor==="b"?"flex-end":"flex-start";
      const pad=(sh.insets||[3.6,7.2,3.6,7.2]).map(v=>(dvNum(v)*scale).toFixed(2)+"px").join(" ");
      const area=sh.paras?.length && pptTextBounds(sh,w,h) || {x:0,y:0,w,h};
      const textBox=`position:absolute;left:${area.x}px;top:${area.y}px;width:${area.w}px;height:${area.h}px;display:flex;flex-direction:column;justify-content:${anchor};box-sizing:border-box;padding:${pad}`;
      return `<div class="dv-shape" data-ppt-geom="${esc(geom)}" style="${css.join(";")}">${drawing}${sh.paras?`<div class="dv-txt" style="${textBox}">${dvPptParas(sh.paras,scale)}</div>`:""}</div>`;
    };
    const h=width*M.ratio;
    const bg=dvPaint(s.background)||dvColor(s.bg)||"#fff";
    return `<div class="dv-slide dv-openxml-slide" style="width:${width}px;height:${h.toFixed(0)}px;background:${bg}">${s.shapes.map(sh=>render(sh,width,h)).join("")}</div>`;
  }

  function dvSlide(s, M, width) {
    if(M.kind === "pptx") return dvPptx(s,M,width);
    const scale = width / (M.wpt || 960);
    const shapes = s.shapes.map((sh) => {
      const box = `left:${sh.x}%;top:${sh.y}%;width:${sh.w}%;height:${sh.h}%`;
      if (sh.t === "pic" && M.kind === "legacy-ppt" && Number.isInteger(sh.pictureRef) && M.pictures?.[sh.pictureRef])
        return `<img class="dv-shape" data-ppt-img="${sh.pictureRef}" style="${box};object-fit:fill" alt="Встроенный рисунок">`;
      if (sh.t === "obj" && M.kind === "legacy-ppt") return `<div class="dv-shape dv-obj" style="${box}">Объект PPT</div>`;
      if (sh.t === "pic") return sh.src ? `<img class="dv-shape" src="${esc(sh.src)}" style="${box};object-fit:fill" alt="">` : `<div class="dv-shape dv-obj" style="${box}">рисунок</div>`;
      if (sh.t === "obj") return `<div class="dv-shape dv-obj" style="${box}">объект (диаграмма, SmartArt)</div>`;
      if (sh.t === "tbl") {
        const tw = (sh.cols || []).reduce((a, b) => a + b, 0) || 1;
        return `<div class="dv-shape" style="${box}"><table class="dv-tbl dv-ptbl"><colgroup>${(sh.cols || []).map((w) => `<col style="width:${(w / tw * 100).toFixed(2)}%">`).join("")}</colgroup><tbody>${sh.rows.map((r) => `<tr>${r.filter((c) => !c.merged).map((c) => `<td${c.span > 1 ? ` colspan="${c.span}"` : ""}${c.rspan > 1 ? ` rowspan="${c.rspan}"` : ""}${c.fill ? ` style="background:${dvColor(c.fill)}"` : ""}><div class="dv-txt">${dvPptParas(c.paras, scale)}</div></td>`).join("")}</tr>`).join("")}</tbody></table></div>`;
      }
      const css = [box];
      if (sh.fill) css.push(`background:${dvColor(sh.fill)}`);
      if (sh.line) css.push(`border:${Math.max(1, scale * 1.5).toFixed(1)}px solid ${dvColor(sh.line)}`);
      if (sh.geom === "ellipse") css.push("border-radius:50%");
      else if (sh.geom === "roundRect") css.push("border-radius:10%");
      const just = sh.anchor === "ctr" ? "center" : sh.anchor === "b" ? "flex-end" : "flex-start";
      return `<div class="dv-shape${["title", "ctrTitle"].includes(sh.ph) ? ` dv-ph-${sh.ph}` : ""}" style="${css.join(";")};justify-content:${just}">${sh.paras ? `<div class="dv-txt">${dvPptParas(sh.paras, scale)}</div>` : ""}</div>`;
    }).join("");
    return `<div class="dv-slide" style="width:${width}px;height:${(width * M.ratio).toFixed(0)}px;${s.bg ? `background:${dvColor(s.bg)}` : ""}">${shapes}</div>`;
  }

  return { dvAlign, dvColor, dvDrawWord, dvOrig, dvParaEdits, dvSlide, placeDrawings, dvPlaceFloats, dvBlocks };
}
