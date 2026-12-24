/** @typedef {{label:string, value:number|null, color?:string, title?:string, text?:string|number, note?:string, sub?:string}} Bar */
/** @typedef {{name:string, color:string, values:(number|null)[], axis?:"pct"|"grade", dash?:boolean}} Series */
/** @typedef {{w?:number, h?:number, max?:number, ticks?:number[], ref?:number, fmt?:(value:number)=>string|number}} Axes */
/** @param {unknown} t */
const svgEsc = (t) => String(t).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
/** @param {unknown} t @param {number} n */
export const clip = (t, n) => (String(t).length > n ? String(t).slice(0, n - 1) + "…" : String(t));
/** Примерная ширина текста в SVG (px) — чтобы длинные ФИО и подписи справа не вылезали за край. */
/** @param {unknown} t */
const svgTextW = (t, size = 12, bold = false) => [...String(t)].reduce((a, ch) => a + (/[\s.,:;!|'()«»]/.test(ch) ? 0.32 : /[А-ЯЁA-ZМШЩЖЮ%]/.test(ch) ? 0.72 : /[мшщжюыф]/.test(ch) ? 0.7 : 0.56), 0) * size * (bold ? 1.06 : 1);
/** Поле слева под подписи строк: не шире доли графика; подпись режется по этому полю. */
/** @param {string[]} labels @param {number} w */
function svgLabelPane(labels, w, size = 12, share = 0.42) {
  const max = Math.max(60, ...labels.map((l) => svgTextW(l, size)));
  const pl = Math.round(Math.min(w * share, max + 18));
  /** @param {string} t */
  const fit = (t) => { t = String(t); if (svgTextW(t, size) <= pl - 14) return t; let k = t.length; while (k > 3 && svgTextW(t.slice(0, k) + "…", size) > pl - 14) k--; return t.slice(0, k) + "…"; };
  return { pl, fit };
}

/** Столбчатая диаграмма. items: [{label, value, color, title}], opts: {w, h, max, fmt, ref} */
/** @param {Bar[]} items @param {Axes} o */
export function svgBars(items, o = {}) {
  const w = o.w || 640, h = o.h || 260, pl = 40, pb = 46, pt = 16, pr = 10;
  let max = o.max ?? Math.max(1, ...items.map((x) => x.value || 0));
  // «круглые» деления для количеств: 0, 4, 8, 12, 16…
  let autoTicks = null;
  if (o.max == null) { const step = Math.max(1, Math.ceil(max / 4)); max = step * 4; autoTicks = [0, step, step * 2, step * 3, step * 4]; }
  const cw = (w - pl - pr) / Math.max(1, items.length);
  const bw = Math.min(56, cw * 0.66);
  /** @param {number} v */
  const y = (v) => pt + (h - pt - pb) * (1 - v / max);
  const ticks = o.ticks || autoTicks || [0, max / 4, max / 2, (3 * max) / 4, max];
  const fmt = o.fmt || ((v) => String(Math.round(v * 100) / 100).replace(".", ","));
  let g = ticks.map((t) => `<line x1="${pl}" x2="${w - pr}" y1="${y(t)}" y2="${y(t)}" stroke="currentColor" stroke-opacity=".12"/><text x="${pl - 6}" y="${y(t) + 4}" text-anchor="end" font-size="11" fill="currentColor" fill-opacity=".7">${svgEsc(fmt(t))}</text>`).join("");
  if (o.ref != null) g += `<line x1="${pl}" x2="${w - pr}" y1="${y(o.ref)}" y2="${y(o.ref)}" stroke="#e03131" stroke-dasharray="4 4" stroke-opacity=".7"/>`;
  items.forEach((it, i) => {
    const cx = pl + cw * i + cw / 2, v = it.value || 0;
    g += `<rect x="${cx - bw / 2}" y="${y(v)}" width="${bw}" height="${Math.max(0, h - pb - y(v))}" rx="4" fill="${it.color || "#5b6ee1"}"><title>${svgEsc(it.title || `${it.label}: ${fmt(v)}`)}</title></rect>`;
    if (it.value != null) g += `<text x="${cx}" y="${y(v) - 5}" text-anchor="middle" font-size="12" font-weight="600" fill="currentColor">${svgEsc(it.text ?? fmt(v))}</text>`;
    g += `<text x="${cx}" y="${h - pb + 16}" text-anchor="middle" font-size="11" fill="currentColor" fill-opacity=".85">${svgEsc(clip(it.label, Math.max(4, Math.floor(cw / 7))))}</text>`;
    if (it.sub) g += `<text x="${cx}" y="${h - pb + 30}" text-anchor="middle" font-size="10" fill="currentColor" fill-opacity=".55">${svgEsc(it.sub)}</text>`;
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}

/** Горизонтальные столбцы (студенты). rows: [{label, value, color, note}] */
/** @param {Bar[]} rows @param {Axes} o */
export function svgHBars(rows, o = {}) {
  const w = o.w || 640, rh = 22, pt = 8;
  const fmt = o.fmt || ((v) => String(Math.round(v * 100) / 100).replace(".", ","));
  const { pl, fit } = svgLabelPane(rows.map((r) => r.label), w);
  // справа — значение и пояснение («84 % пропусков 2»): поле под самое длинное, не больше трети ширины
  /** @param {Bar} r */
  const tail = (r) => svgTextW(r.value != null ? fmt(r.value) : "—", 12, true) + (r.note ? svgTextW(" " + r.note, 12) : 0);
  const pr = Math.round(Math.min(w * 0.34, Math.max(48, ...rows.map(tail)) + 14));
  const h = pt * 2 + rows.length * rh;
  const max = o.max ?? Math.max(1, ...rows.map((r) => r.value || 0));
  /** @param {number} v */
  const x = (v) => pl + (w - pl - pr) * (v / max);
  let g = "";
  if (o.ref != null) g += `<line x1="${x(o.ref)}" x2="${x(o.ref)}" y1="${pt}" y2="${h - pt}" stroke="#e03131" stroke-dasharray="4 4" stroke-opacity=".7"/>`;
  rows.forEach((r, i) => {
    const yy = pt + i * rh;
    g += `<text x="${pl - 8}" y="${yy + 15}" text-anchor="end" font-size="12" fill="currentColor"><title>${svgEsc(r.label)}</title>${svgEsc(fit(r.label))}</text>`;
    if (r.value != null) g += `<rect x="${pl}" y="${yy + 4}" width="${Math.max(2, x(r.value) - pl)}" height="${rh - 8}" rx="3" fill="${r.color || "#5b6ee1"}"><title>${svgEsc(`${r.label}: ${fmt(r.value)}${r.note ? " — " + r.note : ""}`)}</title></rect>`;
    g += `<text x="${r.value != null ? x(r.value) + 6 : pl + 4}" y="${yy + 15}" font-size="12" font-weight="600" fill="currentColor">${r.value != null ? svgEsc(fmt(r.value)) : "—"}${r.note ? `<tspan font-weight="400" fill-opacity=".6"> ${svgEsc(r.note)}</tspan>` : ""}</text>`;
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}

/** Полосы из частей (оценки 5/4/3/2/нет по темам). rows: [{label, parts:[[value, color, name]]}] */
/** @param {{label:string, parts:[number,string,string][]}[]} rows @param {{w?:number,legend?:[string,string][]}} o */
export function svgStacks(rows, o = {}) {
  const w = o.w || 640, rh = 26, pr = 10, pt = 8, legend = o.legend || [];
  const { pl, fit } = svgLabelPane(rows.map((r) => r.label), w, 12, 0.36);
  const h = pt * 2 + rows.length * rh + (legend.length ? 24 : 0);
  let g = "";
  rows.forEach((r, i) => {
    const yy = pt + i * rh, tot = r.parts.reduce((a, p) => a + p[0], 0) || 1;
    let x0 = pl;
    g += `<text x="${pl - 8}" y="${yy + 17}" text-anchor="end" font-size="12" fill="currentColor"><title>${svgEsc(r.label)}</title>${svgEsc(fit(r.label))}</text>`;
    r.parts.forEach(([v, c, name]) => {
      if (!v) return;
      const ww = (w - pl - pr) * (v / tot);
      g += `<rect x="${x0}" y="${yy + 4}" width="${ww}" height="${rh - 8}" fill="${c}"><title>${svgEsc(`${r.label} — ${name}: ${v}`)}</title></rect>`;
      if (ww > 18) g += `<text x="${x0 + ww / 2}" y="${yy + 17}" text-anchor="middle" font-size="11" font-weight="600" fill="#fff">${v}</text>`;
      x0 += ww;
    });
  });
  if (legend.length) {
    let lx = pl;
    const ly = h - 12;
    legend.forEach(([c, name]) => { g += `<rect x="${lx}" y="${ly - 9}" width="10" height="10" rx="2" fill="${c}"/><text x="${lx + 14}" y="${ly}" font-size="11" fill="currentColor">${svgEsc(name)}</text>`; lx += 24 + name.length * 6.5; });
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}

/** Линии по темам: series: [{name, color, values:[...], axis:"grade"|"pct"}] */
/** @param {string[]} labels @param {Series[]} series @param {Axes} o */
export function svgLines(labels, series, o = {}) {
  const w = o.w || 640, h = o.h || 280, pl = 60, pr = 70, pt = 16, pb = 58;
  const n = Math.max(1, labels.length);
  /** @param {number} i */
  const x = (i) => pl + (n === 1 ? (w - pl - pr) / 2 : ((w - pl - pr) * i) / (n - 1));
  /** @param {number} v */
  const yG = (v) => pt + (h - pt - pb) * (1 - (v - 2) / 3);
  /** @param {number} v */
  const yP = (v) => pt + (h - pt - pb) * (1 - v / 100);
  let g = [2, 3, 4, 5].map((t) => `<line x1="${pl}" x2="${w - pr}" y1="${yG(t)}" y2="${yG(t)}" stroke="currentColor" stroke-opacity=".12"/><text x="${pl - 6}" y="${yG(t) + 4}" text-anchor="end" font-size="11" fill="currentColor" fill-opacity=".7">${t}</text>`).join("");
  if (series.some((s) => s.axis === "pct")) g += [0, 50, 100].map((t) => `<text x="${w - pr + 6}" y="${yP(t) + 4}" font-size="11" fill="currentColor" fill-opacity=".6">${t}%</text>`).join("");
  labels.forEach((l, i) => { g += `<text x="${x(i)}" y="${h - pb + 16}" text-anchor="middle" font-size="11" fill="currentColor" fill-opacity=".85">${svgEsc(clip(l, Math.max(4, Math.floor((w - pl - pr) / n / 7))))}</text>`; });
  series.forEach((s) => {
    const yy = s.axis === "pct" ? yP : yG;
    const pts = s.values.map((v, i) => (v == null ? null : [x(i), yy(v)]));
    let d = "", pen = false;
    pts.forEach((p) => { if (!p) { pen = false; return; } d += `${pen ? "L" : "M"}${p[0].toFixed(1)},${p[1].toFixed(1)} `; pen = true; });
    g += `<path d="${d}" fill="none" stroke="${s.color}" stroke-width="2.5" ${s.dash ? 'stroke-dasharray="6 4"' : ""}/>`;
    pts.forEach((p, i) => { const value = s.values[i]; if (p && value != null) g += `<circle cx="${p[0]}" cy="${p[1]}" r="4" fill="${s.color}"><title>${svgEsc(`${labels[i]} — ${s.name}: ${s.axis === "pct" ? Math.round(value) + " %" : String(Math.round(value * 100) / 100).replace(".", ",")}`)}</title></circle>`; });
  });
  let lx = pl;
  series.forEach((s) => { g += `<rect x="${lx}" y="${h - 18}" width="14" height="4" fill="${s.color}"/><text x="${lx + 18}" y="${h - 13}" font-size="11" fill="currentColor">${svgEsc(s.name)}</text>`; lx += 30 + s.name.length * 6.5; });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}

/** SVG → PNG (data URL) на белом фоне, тёмным текстом — для Word и картинок. */
/** @param {string} svg @returns {Promise<{png:string,w:number,h:number}>} */
export function svgToPng(svg, scale = 2) {
  return new Promise((resolve, reject) => {
    const m = svg.match(/viewBox="0 0 ([\d.]+) ([\d.]+)"/);
    const w = m ? +m[1] : 640, h = m ? +m[2] : 300;
    const src = svg.replace("<svg ", `<svg style="color:#1d2433" `).replace(/currentColor/g, "#1d2433");
    const img = new Image();
    img.onload = () => {
      const c = document.createElement("canvas");
      c.width = w * scale; c.height = h * scale;
      const x = c.getContext("2d");
      if (!x) { reject(new Error("Недоступен контекст Canvas 2D")); return; }
      x.fillStyle = "#fff"; x.fillRect(0, 0, c.width, c.height);
      x.drawImage(img, 0, 0, c.width, c.height);
      resolve({ png: c.toDataURL("image/png"), w, h });
    };
    img.onerror = () => reject(new Error("не удалось нарисовать график"));
    img.src = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(src);
  });
}

/** Сгруппированные столбцы: cats — подписи, series: [{name, color, values}] (значения по cats). */
/** @param {string[]} cats @param {Series[]} series @param {Axes} o */
export function svgGroupBars(cats, series, o = {}) {
  const w = o.w || 640, h = o.h || 260, pl = 40, pb = 54, pt = 18, pr = 10;
  let max = o.max ?? Math.max(1, ...series.flatMap((s) => s.values.map((v) => v || 0)));
  let ticks = o.ticks;
  if (!ticks) { const step = o.max != null ? max / 5 : Math.max(1, Math.ceil(max / 4)); if (o.max == null) max = step * 4; ticks = Array.from({ length: (o.max != null ? 5 : 4) + 1 }, (_, i) => step * i); }
  const cw = (w - pl - pr) / Math.max(1, cats.length);
  const bw = Math.min(30, (cw * 0.78) / Math.max(1, series.length));
  /** @param {number} v */
  const y = (v) => pt + (h - pt - pb) * (1 - v / max);
  const fmt = o.fmt || ((v) => String(Math.round(v * 100) / 100).replace(".", ","));
  let g = ticks.map((t) => `<line x1="${pl}" x2="${w - pr}" y1="${y(t)}" y2="${y(t)}" stroke="currentColor" stroke-opacity=".12"/><text x="${pl - 6}" y="${y(t) + 4}" text-anchor="end" font-size="11" fill="currentColor" fill-opacity=".7">${svgEsc(fmt(t))}</text>`).join("");
  if (o.ref != null) g += `<line x1="${pl}" x2="${w - pr}" y1="${y(o.ref)}" y2="${y(o.ref)}" stroke="#e03131" stroke-dasharray="4 4" stroke-opacity=".7"/>`;
  cats.forEach((c, i) => {
    const x0 = pl + cw * i + (cw - bw * series.length) / 2;
    series.forEach((s, k) => {
      const v = s.values[i];
      if (v == null) return;
      g += `<rect x="${x0 + k * bw + 1}" y="${y(v)}" width="${bw - 2}" height="${Math.max(0, h - pb - y(v))}" rx="3" fill="${s.color}"><title>${svgEsc(`${c} — ${s.name}: ${fmt(v)}`)}</title></rect>`;
      if (bw >= 16) g += `<text x="${x0 + k * bw + bw / 2}" y="${y(v) - 4}" text-anchor="middle" font-size="10.5" font-weight="600" fill="currentColor">${svgEsc(fmt(v))}</text>`;
    });
    g += `<text x="${pl + cw * i + cw / 2}" y="${h - pb + 16}" text-anchor="middle" font-size="11" fill="currentColor" fill-opacity=".85">${svgEsc(clip(c, Math.max(4, Math.floor(cw / 7))))}</text>`;
  });
  let lx = pl;
  series.forEach((s) => { g += `<rect x="${lx}" y="${h - 16}" width="10" height="10" rx="2" fill="${s.color}"/><text x="${lx + 14}" y="${h - 7}" font-size="11" fill="currentColor">${svgEsc(s.name)}</text>`; lx += 30 + s.name.length * 6.5; });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}

/** Горизонтальные столбцы по нескольким рядам (студент: работы, тесты, общий). */
/** @param {{label:string,values:(number|null)[]}[]} rows @param {{name:string,color:string}[]} series @param {Axes} o */
export function svgHMulti(rows, series, o = {}) {
  const w = o.w || 640, bh = 7, gap = 8, pr = 50, pt = 8;
  const { pl, fit } = svgLabelPane(rows.map((r) => r.label), w);
  const rh = bh * series.length + gap;
  const h = pt * 2 + rows.length * rh + 22;
  const max = o.max ?? 5;
  /** @param {number} v */
  const x = (v) => pl + (w - pl - pr) * (v / max);
  /** @param {number} v */
  const fmt = (v) => String(Math.round(v * 100) / 100).replace(".", ",");
  let g = "";
  if (o.ref != null) g += `<line x1="${x(o.ref)}" x2="${x(o.ref)}" y1="${pt}" y2="${h - 26}" stroke="#e03131" stroke-dasharray="4 4" stroke-opacity=".7"/>`;
  rows.forEach((r, i) => {
    const yy = pt + i * rh;
    g += `<text x="${pl - 8}" y="${yy + (bh * series.length) / 2 + 4}" text-anchor="end" font-size="12" fill="currentColor"><title>${svgEsc(r.label)}</title>${svgEsc(fit(r.label))}</text>`;
    series.forEach((s, k) => {
      const v = r.values[k];
      if (v == null) return;
      g += `<rect x="${pl}" y="${yy + k * bh}" width="${Math.max(2, x(v) - pl)}" height="${bh - 1}" rx="2" fill="${s.color}"><title>${svgEsc(`${r.label} — ${s.name}: ${fmt(v)}`)}</title></rect>`;
    });
    const last = r.values[series.length - 1];
    if (last != null) g += `<text x="${x(Math.max(...r.values.filter((v) => v != null))) + 6}" y="${yy + (bh * series.length) / 2 + 4}" font-size="11" font-weight="600" fill="currentColor">${fmt(last)}</text>`;
  });
  let lx = pl;
  series.forEach((s) => { g += `<rect x="${lx}" y="${h - 16}" width="10" height="10" rx="2" fill="${s.color}"/><text x="${lx + 14}" y="${h - 7}" font-size="11" fill="currentColor">${svgEsc(s.name)}</text>`; lx += 30 + s.name.length * 6.5; });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}
/** Точечный график: points [{x, y, label, color}], оси от 0 до xmax / от ymin до ymax. */
/** @param {{x:number,y:number,label:string,color?:string}[]} points @param {{w?:number,h?:number,xmax?:number,ymin?:number,ymax?:number,xunit?:string,ref?:number,xlabel?:string,ylabel?:string}} o */
export function svgScatter(points, o = {}) {
  const w = o.w || 640, h = o.h || 320, pl = 48, pr = 16, pt = 14, pb = 44;
  const xmax = o.xmax ?? 100, ymin = o.ymin ?? 2, ymax = o.ymax ?? 5;
  /** @param {number} v */
  const X = (v) => pl + ((w - pl - pr) * v) / xmax;
  /** @param {number} v */
  const Y = (v) => pt + (h - pt - pb) * (1 - (v - ymin) / (ymax - ymin));
  let g = "";
  for (let t = ymin; t <= ymax + 1e-9; t += 1) g += `<line x1="${pl}" x2="${w - pr}" y1="${Y(t)}" y2="${Y(t)}" stroke="currentColor" stroke-opacity=".12"/><text x="${pl - 6}" y="${Y(t) + 4}" text-anchor="end" font-size="11" fill="currentColor" fill-opacity=".7">${t}</text>`;
  for (let t = 0; t <= xmax; t += xmax / 4) g += `<line x1="${X(t)}" x2="${X(t)}" y1="${pt}" y2="${h - pb}" stroke="currentColor" stroke-opacity=".08"/><text x="${X(t)}" y="${h - pb + 16}" text-anchor="middle" font-size="11" fill="currentColor" fill-opacity=".7">${Math.round(t)}${o.xunit || ""}</text>`;
  if (o.ref != null) g += `<line x1="${pl}" x2="${w - pr}" y1="${Y(o.ref)}" y2="${Y(o.ref)}" stroke="#e03131" stroke-dasharray="4 4" stroke-opacity=".7"/>`;
  g += `<text x="${(pl + w - pr) / 2}" y="${h - 8}" text-anchor="middle" font-size="11.5" fill="currentColor" fill-opacity=".8">${svgEsc(o.xlabel || "")}</text><text transform="translate(13 ${(pt + h - pb) / 2}) rotate(-90)" text-anchor="middle" font-size="11.5" fill="currentColor" fill-opacity=".8">${svgEsc(o.ylabel || "")}</text>`;
  for (const p of points) g += `<circle cx="${X(p.x)}" cy="${Y(Math.max(ymin, Math.min(ymax, p.y)))}" r="6" fill="${p.color || "#5b6ee1"}" fill-opacity=".85" stroke="#fff" stroke-width="1.5"><title>${svgEsc(`${p.label}: ${Math.round(p.x)}${o.xunit || ""}, ${String(Math.round(p.y * 100) / 100).replace(".", ",")}`)}</title></circle>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" font-family="Segoe UI, Arial, sans-serif">${g}</svg>`;
}
