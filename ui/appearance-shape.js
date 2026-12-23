/* Shared shape renderer for the main window, previews and the chat window. */
/** @param {unknown} n */
const mattePixels = (n) => Math.min(24, Math.max(0, Number(n) || 0));
/** @param {unknown} n */
const mattePercent = (n) => Math.round(mattePixels(n) * 100 / 24);
const CS_DEF = { radius: 14, shadow: "base", border: 1, pattern: "base", margin: "base", density: "normal", btn: "base", caps: false, blur: 0 };
/**
 * Build CSS shared by the chat, main window and style preview.
 * @param {{id: string, opts?: Partial<typeof CS_DEF>}} c
 * @returns {string}
 */
function customStyleCss(c) {
  const o = { ...CS_DEF, ...(c.opts || {}) };
  const R = `:root[data-cstyle="${c.id}"]`, P = `.pv[data-cstyle="${c.id}"]`;
  // правила стиля окна не должны задевать превью других стилей в «Оформлении»
  /** @param {string} x */
  const sel = (x) => `${R} ${x}:not(.pv ${x}), ${P} ${x}`;
  const out = [];
  const r = Math.max(0, Math.min(30, +o.radius));
  out.push(`${R}, ${P} { --r-s: ${Math.round(r * 0.57)}px; --r-m: ${r}px; --r-l: ${Math.round(r * 1.57)}px; }`);
  out.push(`${sel(".card")}, ${sel(".modal")}, ${sel(".drawer")}, ${sel(".sheet")} { border-radius: var(--r-l) !important; }`);
  out.push(`${sel(".btn")}, ${sel(".input")}, ${sel(".select")}, ${sel(".chip")} { border-radius: ${o.btn === "pill" ? "999px" : o.btn === "square" ? "2px" : "var(--r-s)"} !important; }`);
  /** @type {Record<string, string>} */
  const shadows = { none: "none", soft: "0 1px 0 rgba(0,0,0,.04), 0 10px 30px -14px rgba(0,0,0,.25)", strong: "0 2px 0 rgba(0,0,0,.06), 0 18px 40px -12px rgba(0,0,0,.45)", hard: "5px 5px 0 var(--ink)" };
  const sh = shadows[o.shadow];
  if (sh) out.push(`${R}, ${P} { --card-shadow: ${sh}; } ${sel(".card")} { box-shadow: ${sh} !important; }`);
  const bw = Math.max(0, Math.min(4, +o.border));
  out.push(`${sel(".card")}, ${sel(".btn")}, ${sel(".input")} { border-width: ${bw}px !important; ${bw ? "border-style: solid !important;" : ""} }`);
  /** @type {Record<string, string>} */
  const patterns = {
    grid: "linear-gradient(var(--grid) 1px, transparent 1px), linear-gradient(90deg, var(--grid) 1px, transparent 1px)",
    lines: "linear-gradient(var(--grid) 1px, transparent 1px)",
    dots: "radial-gradient(var(--grid) 1.3px, transparent 1.7px)",
    none: "none",
  };
  const pat = patterns[o.pattern];
  if (pat) out.push(`${sel(".sheet")} { background-image: ${pat} !important; background-size: 22px 22px !important; }`);
  if (o.margin === "on") out.push(`${sel(".margin-line")} { display: block !important; }`);
  if (o.margin === "off") out.push(`${sel(".margin-line")} { display: none !important; }`);
  if (o.density === "compact") out.push(`${sel(".view")} { padding-top: 22px !important; padding-bottom: 40px !important; } ${sel(".card.pad")}, ${sel(".pad")} { padding: 12px 14px !important; } ${sel(".btn")} { padding-top: 6px !important; padding-bottom: 6px !important; }`);
  if (o.density === "roomy") out.push(`${sel(".view")} { padding-top: 46px !important; padding-bottom: 80px !important; } ${sel(".card.pad")}, ${sel(".pad")} { padding: 26px 28px !important; } ${sel(".btn")} { padding-top: 11px !important; padding-bottom: 11px !important; }`);
  if (o.caps) out.push(`${sel(".page-title")}, ${sel("h2")}, ${sel("h3")} { text-transform: uppercase; letter-spacing: .04em; }`);
  out.push(`${R}, ${P} { --matte: ${mattePixels(o.blur) * 100 / 24}; }`);
  return out.join("\n");
}
