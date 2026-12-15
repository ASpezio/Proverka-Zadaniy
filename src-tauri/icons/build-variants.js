"use strict";

// Векторные исходники двух ярлыков. Для перерисовки: node build-variants.js
// (нужен sharp 0.35; в обычную сборку входят только готовые PNG и ICO).
const fs = require("node:fs");
const path = require("node:path");
const sharp = require("sharp");
const sizes = [16, 24, 32, 48, 64, 128, 256];

// На маленьких значках привязываем сетку к пикселям, иначе линии слипаются.
function journal(n) {
  const scale = 1024 / n;
  const [x, y, w, pad, gap] = {
    16: [7, 7, 7, 1, 1],
    24: [11, 11, 11, 2, 1],
    32: [15, 16, 13, 2, 1],
  }[n] || [0.47 * n, 0.50 * n, 0.41 * n, 0.065 * n, 0.028 * n].map(Math.round);
  const a = w - pad * 2;
  const rows = n === 16 ? 2 : 3;
  const h = Math.round((a - gap * (rows - 1)) / rows);
  const head = a - (h + gap) * (rows - 1);
  const cols = n < 32 ? 2 : 3;
  const col = Math.round((a - gap * (cols - 1)) / (n >= 48 ? 4 : cols));
  const radius = n <= 32 ? 0 : a / 38;
  const cell = (cx, cy, cw, ch) => `<rect x="${cx}" y="${cy}" width="${cw}" height="${ch}" rx="${radius}"/>`;
  let cells = cell(0, 0, a, head);
  for (let i = 1; i < rows; i++) {
    const cy = a - (h + gap) * (rows - i) + gap;
    const start = a - (col + gap) * (cols - 1);
    cells += cell(0, cy, start, h);
    for (let j = 1; j < cols; j++) cells += cell(a - (col + gap) * j + gap, cy, col, h);
  }
  return `<g transform="scale(${scale}) translate(${x} ${y})">
    <rect width="${w}" height="${w}" rx="${w / 5}" fill="url(#violet)"/>
    <g transform="translate(${pad} ${pad})" fill="white">${cells}</g></g>`;
}

function checking(n) {
  return `<g transform="translate(692 700) scale(${n <= 24 ? 1.07 : 1})">
    <path d="M-25 -220Q0 -230 25 -220L194 -153Q216 -145 216 -119V-44
      C216 103 107 190 24 226Q0 237 -24 226C-107 190 -216 103 -216 -44
      V-119Q-216 -145 -194 -153Z" fill="url(#orange)"/>
    <path d="M-110 -3L-32 75 110 -83" fill="none" stroke="white"
      stroke-width="${n <= 24 ? 78 : 65}" stroke-linecap="round" stroke-linejoin="round"/></g>`;
}

function svg(badge, n) {
  const lines = n === 16 ? "M352 288H608M352 416H498"
    : n === 24 ? "M342 278H608M342 363H522M342 448H445"
    : "M337 317H613M337 397H543M337 477H569M337 557H432";
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${n}" height="${n}" viewBox="0 0 1024 1024">
    <defs>
      <linearGradient id="base" gradientUnits="userSpaceOnUse" x2="1024" y2="1024">
        <stop stop-color="#7c5cff"/><stop offset=".61" stop-color="#22d3ee"/><stop offset="1" stop-color="#34d399"/>
      </linearGradient>
      <linearGradient id="orange" x2=".45" y2="1">
        <stop stop-color="#ff8625"/><stop offset="1" stop-color="#e14215"/>
      </linearGradient>
      <linearGradient id="violet" x2=".45" y2="1">
        <stop stop-color="#7252ee"/><stop offset="1" stop-color="#4122b2"/>
      </linearGradient>
    </defs>
    <rect x="40" y="40" width="944" height="944" rx="228" fill="url(#base)"/>
    <g fill="white">
      <rect x="250" y="190" width="450" height="610" rx="50"/>
      <path d="M790 154L811 229 886 250 811 271 790 346 769 271 694 250 769 229Z"/>
      ${n > 16 ? '<path d="M860 374L870 410 906 420 870 430 860 466 850 430 814 420 850 410Z"/>' : ''}
    </g>
    <path d="${lines}"
      stroke="#7c5cff" stroke-width="${n === 16 ? 60 : n === 24 ? 44 : 35}" stroke-linecap="round"/>
    ${badge(n)}
  </svg>`;
}

// Как и в icon.ico, каждый размер хранится отдельным 32-битным PNG.
function ico(frames) {
  const dir = Buffer.alloc(6 + 16 * frames.length);
  dir.writeUInt16LE(1, 2);
  dir.writeUInt16LE(frames.length, 4);
  let offset = dir.length;
  frames.forEach((frame, i) => {
    const p = 6 + i * 16;
    dir[p] = dir[p + 1] = sizes[i] % 256;
    dir.writeUInt16LE(1, p + 4);
    dir.writeUInt16LE(32, p + 6);
    dir.writeUInt32LE(frame.length, p + 8);
    dir.writeUInt32LE(offset, p + 12);
    offset += frame.length;
  });
  return Buffer.concat([dir, ...frames]);
}

async function generate(name, badge) {
  const dir = path.join(__dirname, name);
  const frames = await Promise.all(sizes.map(n => sharp(Buffer.from(svg(badge, n)))
    .png({ compressionLevel: 9, adaptiveFiltering: true }).toBuffer()));
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "icon.png"), frames.at(-1));
  fs.writeFileSync(path.join(dir, "icon.ico"), ico(frames));
}

Promise.all([generate("journal", journal), generate("checking", checking)])
  .catch(error => { console.error(error); process.exitCode = 1; });
