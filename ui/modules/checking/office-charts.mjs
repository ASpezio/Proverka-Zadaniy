/** Диаграмма документа (Excel/Word) как SVG: столбцы, полосы, линии, области, круговая, точки. */
let chartId=0;
const DV_PAL = ["#4472c4", "#ed7d31", "#a5a5a5", "#ffc000", "#5b9bd5", "#70ad47", "#264478", "#9e480e", "#636363", "#997300"];
/** @typedef {{name?:string,kind?:string,vals:(number|string|null)[],cats?:string[]}} OfficeSeries */
/** @typedef {{title?:string,type:string,series?:OfficeSeries[],palette?:string[],hasLegend?:boolean,axis?:{min?:number,max?:number,majorUnit?:number}}} OfficeChart */
/** @param {OfficeChart|null} ch @param {number} W @param {number} H @param {(text:string)=>string} esc */
export function officeChart(ch, W, H, esc) {
  if (!ch || !ch.series?.length) return `<div class="dv-noimg">диаграмма</div>`;
  W = Math.max(260, Math.min(W || 520, 1400)); H = Math.max(180, Math.min(H || 300, 900));
  const ser = ch.series.slice(0, 10);
  const ppt = typeof ch.hasLegend === "boolean";
  const palette = ch.palette?.length ? ch.palette.map((color,i)=>/^#[\da-fA-F]{6}$/u.test(color)?color:DV_PAL[i % DV_PAL.length]) : DV_PAL;
  const tickFont = ppt ? 13 : 10, categoryFont = ppt ? 13 : 10.5;
  /** @type {string[]} */
  const empty = [];
  const cats = ser.reduce((a, s) => (s.cats && s.cats.length > a.length ? s.cats : a), empty);
  const n = Math.max(cats.length, ...ser.map((s) => s.vals.length));
  /** @param {number|string|null} v */
  const num = (v) => (v == null ? null : +v);
  /** @param {number|null} v */
  const fmt = (v) => (v == null ? "" : (v!==0 && (Math.abs(v)<.001 || Math.abs(v)>1e12) ? v.toExponential(2) : String(Math.round(v * 1000) / 1000)).replace(".", ","));
  const title = ch.title ? `<text x="${W / 2}" y="18" text-anchor="middle" font-size="14" font-weight="600" fill="#222">${esc(ch.title)}</text>` : "";
  const top = ch.title ? 30 : 12;
  const legendH = (ch.hasLegend ?? (ser.length > 1 || ch.type === "pie" || ch.type === "doughnut")) ? 22 : 0;
  let g = "";
  if (ch.type === "pie" || ch.type === "doughnut") {
    const s0 = ser[0], vals = s0.vals.map((v) => Math.max(0, num(v) || 0)), sum = vals.reduce((a, b) => a + b, 0) || 1;
    const cx = W / 2, cy = top + (H - top - legendH) / 2, r = Math.min(W / 2 - 20, (H - top - legendH) / 2 - 6), ri = ch.type === "doughnut" ? r * 0.55 : 0;
    let a0 = -Math.PI / 2;
    vals.forEach((v, i) => {
      const a1 = a0 + (v / sum) * Math.PI * 2, big = a1 - a0 > Math.PI ? 1 : 0;
      /** @param {number} a @param {number} rr */
      const p = (a, rr) => `${cx + rr * Math.cos(a)},${cy + rr * Math.sin(a)}`;
      const d = ri ? `M${p(a0, r)} A${r},${r} 0 ${big} 1 ${p(a1, r)} L${p(a1, ri)} A${ri},${ri} 0 ${big} 0 ${p(a0, ri)}Z` : `M${cx},${cy} L${p(a0, r)} A${r},${r} 0 ${big} 1 ${p(a1, r)}Z`;
      if (v > 0 && v / sum > 0.9999) g += `<circle cx="${cx}" cy="${cy}" r="${ri ? (r + ri) / 2 : r / 2}" fill="none" stroke="${palette[i % palette.length]}" stroke-width="${ri ? r - ri : r}"><title>${esc(cats[i] || "")}: ${fmt(v)} (100 %)</title></circle>`;
      else if (v > 0) g += `<path d="${d}" fill="${palette[i % palette.length]}" stroke="#fff" stroke-width="1"><title>${esc(cats[i] || "")}: ${fmt(v)} (${Math.round((v / sum) * 100)} %)</title></path>`;
      a0 = a1;
    });
    const lg = legendH ? cats.slice(0, 12).map((c, i) => `<tspan fill="${palette[i % palette.length]}">■</tspan> ${esc(String(c).slice(0, 18))}`).join("   ") : "";
    return `<svg class="dv-chart" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" font-family="Calibri, Carlito, Segoe UI, sans-serif">${title}${g}<text x="${W / 2}" y="${H - 6}" text-anchor="middle" font-size="11" fill="#333">${lg}</text></svg>`;
  }
  const all = ser.flatMap((s) => s.vals.map(num)).filter((v) => v != null).filter(Number.isFinite);
  if (!all.length) return `<div class="dv-noimg">диаграмма без данных</div>`;
  const axis = ch.axis || {};
  let lo = axis.min ?? Math.min(0,...all), hi = axis.max ?? Math.max(0,...all);
  if (hi === lo) hi = lo + 1;
  const range = hi - lo;
  if (!Number.isFinite(range) || !(range > 0)) return `<div class="dv-noimg">Диапазон оси недоступен. Числа приведены в тексте слайда.</div>`;
  const step = (() => {
    const raw = range / (ppt ? 7 : 5) || range, power = 10 ** Math.floor(Math.log10(raw));
    return (axis.majorUnit && axis.majorUnit > 0 && axis.majorUnit >= range/64) ? axis.majorUnit :
      ([1, 2, 2.5, 5, 10].map((k) => k * power).find((k) => k >= raw) || raw);
  })();
  if (axis.min == null) lo = Math.floor(lo / step) * step;
  if (axis.max == null) hi = Math.ceil(hi / step) * step;
  if(!Number.isFinite(hi-lo) || !(hi > lo)) return '<div class="dv-noimg">Диапазон оси недоступен.</div>';
  const horiz = ch.type === "hbar";
  const pl = horiz ? Math.min(160, 14 + Math.max(...cats.map((c) => String(c).length)) * 6.5) : 44, pr = 12, pb = (horiz ? 24 : 34) + legendH, pt = top;
  const iw = W - pl - pr, ih = H - pt - pb;
  /** @param {number} v */
  const vx = (v) => pl + ((v - lo) / (hi - lo)) * iw;
  /** @param {number} v */
  const vy = (v) => pt + ih - ((v - lo) / (hi - lo)) * ih;
  for (let tick = 0, count = Math.min(65, Math.floor((hi-lo)/step + 1e-8)); tick <= count; tick++) {
    const v = lo + tick * step;
    g += horiz ? `<line x1="${vx(v)}" x2="${vx(v)}" y1="${pt}" y2="${pt + ih}" stroke="#ddd"/><text x="${vx(v)}" y="${pt + ih + 14}" text-anchor="middle" font-size="${tickFont}" fill="#555">${fmt(v)}</text>`
      : `<line x1="${pl}" x2="${pl + iw}" y1="${vy(v)}" y2="${vy(v)}" stroke="#ddd"/><text x="${pl - 6}" y="${vy(v) + 3}" text-anchor="end" font-size="${tickFont}" fill="#555">${fmt(v)}</text>`;
  }
  const slot = (horiz ? ih : iw) / Math.max(1, n);
  /** @param {number} i */
  const lab = (i) => String(cats[i] ?? i + 1);
  for (let i = 0; i < n; i++) {
    if (horiz) g += `<text x="${pl - 6}" y="${pt + slot * (i + 0.5) + 4}" text-anchor="end" font-size="${categoryFont}" fill="#333">${esc(lab(i).slice(0, 24))}</text>`;
    else if (n <= 40 || i % Math.ceil(n / 40) === 0) g += `<text x="${pl + slot * (i + 0.5)}" y="${pt + ih + 14}" text-anchor="middle" font-size="${categoryFont}" fill="#333">${esc(lab(i).slice(0, Math.max(3, Math.floor(slot / 6))))}</text>`;
  }
  const bars = ser.filter((s) => (s.kind || ch.type) === "bar" || (s.kind || ch.type) === "hbar");
  const bw = slot * 0.8 / Math.max(1, bars.length);
  const clip = "office-plot-"+ ++chartId;
  g += `<defs><clipPath id="${clip}"><rect x="${pl}" y="${pt}" width="${iw}" height="${ih}"/></clipPath></defs><g clip-path="url(#${clip})">`;
  ser.forEach((s, si) => {
    const col = palette[si % palette.length], kind = s.kind || ch.type;
    if (kind === "bar" || kind === "hbar") {
      const bi = bars.indexOf(s);
      s.vals.forEach((v, i) => {
        v = num(v); if (v == null) return;
        if (horiz) { const y = pt + slot * i + slot * 0.1 + bw * bi; g += `<rect x="${Math.min(vx(0), vx(v))}" y="${y}" width="${Math.abs(vx(v) - vx(0))}" height="${Math.max(1, bw - 1)}" fill="${col}"><title>${esc(s.name || "")} ${esc(lab(i))}: ${fmt(v)}</title></rect>`; }
        else { const x = pl + slot * i + slot * 0.1 + bw * bi; g += `<rect x="${x}" y="${Math.min(vy(0), vy(v))}" width="${Math.max(1, bw - 1)}" height="${Math.abs(vy(v) - vy(0))}" fill="${col}"><title>${esc(s.name || "")} ${esc(lab(i))}: ${fmt(v)}</title></rect>`; }
      });
    } else {
      const ptsA = s.vals.flatMap((raw, i) => {
        const value = num(raw);
        return value == null ? [] : [{x:pl + slot * (i + 0.5), y:vy(value), value}];
      });
      if (kind === "area" && ptsA.length) g += `<path d="M${ptsA[0].x},${vy(0)} ${ptsA.map((p) => `L${p.x},${p.y}`).join(" ")} L${ptsA[ptsA.length - 1].x},${vy(0)}Z" fill="${col}" opacity=".45"/>`;
      if (kind !== "scatter") g += `<polyline points="${ptsA.map((p) => `${p.x},${p.y}`).join(" ")}" fill="none" stroke="${col}" stroke-width="2"/>`;
      ptsA.forEach((p) => (g += `<circle cx="${p.x}" cy="${p.y}" r="${kind === "scatter" ? 3.5 : 2.5}" fill="${col}"><title>${esc(s.name || "")}: ${fmt(p.value)}</title></circle>`));
    }
  });
  g += "</g>";
  const baseline=Math.max(lo,Math.min(hi,0));
  g += horiz ? `<line x1="${vx(baseline)}" x2="${vx(baseline)}" y1="${pt}" y2="${pt + ih}" stroke="#888"/>` : `<line x1="${pl}" x2="${pl + iw}" y1="${vy(baseline)}" y2="${vy(baseline)}" stroke="#888"/>`;
  const lg = legendH ? `<text x="${W / 2}" y="${H - 6}" text-anchor="middle" font-size="11" fill="#333">${ser.map((s, i) => `<tspan fill="${palette[i % palette.length]}">■</tspan> ${esc(String(s.name || `Ряд ${i + 1}`).slice(0, 24))}`).join("   ")}</text>` : "";
  return `<svg class="dv-chart" viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" font-family="Calibri, Carlito, Segoe UI, sans-serif">${title}${g}${lg}</svg>`;
}
