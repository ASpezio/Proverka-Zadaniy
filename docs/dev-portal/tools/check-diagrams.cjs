/* Build the portal first. This tests painted SVG geometry, not only document overflow. */
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');
const { chromium } = require('playwright');

const root = path.resolve(__dirname, '../site');
const mime = { '.html': 'text/html;charset=utf-8', '.js': 'application/javascript', '.css': 'text/css',
  '.woff2': 'font/woff2', '.png': 'image/png', '.webp': 'image/webp', '.webm': 'video/webm' };
const server = http.createServer((req, res) => {
  const name = path.resolve(root, '.' + new URL(req.url, 'http://localhost').pathname);
  if (!name.startsWith(root + path.sep) || !fs.existsSync(name) || !fs.statSync(name).isFile()) {
    res.writeHead(404); res.end(); return;
  }
  res.setHeader('content-type', mime[path.extname(name)] || 'application/octet-stream');
  fs.createReadStream(name).pipe(res);
});

function labels(svg) {
  const all = [...svg.querySelectorAll('text')], issues = [];
  const bounds = svg.getBoundingClientRect();
  const rendered = all.map(e => [e, e.getBoundingClientRect()]);
  for (const [i, [e, r]] of rendered.entries()) {
    if (!r.width || !r.height) { issues.push('missing: ' + e.textContent); continue; }
    if (r.left < bounds.left - 1 || r.right > bounds.right + 1 ||
        r.top < bounds.top - 1 || r.bottom > bounds.bottom + 1) issues.push('clipped: ' + e.textContent);
    for (const [b, s] of rendered.slice(i + 1)) {
      if (Math.min(r.right, s.right) - Math.max(r.left, s.left) > 1 &&
          Math.min(r.bottom, s.bottom) - Math.max(r.top, s.top) > .4 * Math.min(r.height, s.height))
        issues.push('overlap: ' + e.textContent + ' / ' + b.textContent);
    }
  }
  return issues;
}
const fontsAndInks = es => es.map(e => [e.textContent, getComputedStyle(e).fontSize, getComputedStyle(e).fontFamily, getComputedStyle(e).fill]);

async function layout(browser, width, theme) {
  const base = 'http://127.0.0.1:' + server.address().port + '/';
  const page = await browser.newPage({ viewport: { width, height: 850 }, isMobile: width < 800,
    hasTouch: width < 800, reducedMotion: 'reduce', colorScheme: theme });
  await page.addInitScript(theme => localStorage.setItem('proverka-book-theme', theme), theme);
  let figures = 0, states = 0, dialogs = 0, atlas = 0;
  try {
    for (const chapter of ['start', 'architecture', 'checking', 'journal', 'platform']) {
      await page.goto(base + chapter + '.html'); await page.evaluate(() => document.fonts.ready);
      for (const figure of await page.locator('.prose figure:is(.micro-diagram,.chapter-plate,.visual-drawing)').all()) {
        const svg = figure.locator('svg:not(.md-nib)').first();
        if (!await svg.count()) continue;
        figures++;
        const title = await svg.locator('title').textContent(), choices = figure.locator('.md-choice');
        const count = await choices.count();
        const inlineVisible = await svg.isVisible();
        if (!inlineVisible) assert.ok(await figure.locator('.plate-mobile:visible,.visual-drawing-list:visible').count(), title + ': no mobile equivalent');
        for (let i = 0; i < Math.max(1, count); i++) {
          states++;
          if (count) {
            await choices.nth(i).evaluate(e => e.click());
            assert.equal(await choices.nth(i).getAttribute('aria-selected'), 'true');
            assert.equal(await svg.locator('g.md-zone-on').getAttribute('data-md-zone'), String(i));
          }
          if (inlineVisible) assert.deepEqual(await svg.evaluate(labels), [], title);
          await figure.locator('.figure-btn').evaluate(b => b.click());
          const dialog = page.locator('#figure-view[open] #figure-canvas svg');
          assert.equal(await dialog.count(), 1, title + ' enlarged at ' + width + ' in ' + theme);
          assert.deepEqual(await dialog.evaluate(labels), [], 'Enlarged: ' + title);
          // The clone is outside .prose: both the semantic font and its theme-sensitive ink must follow it.
          if (await figure.evaluate(f => f.matches('.visual-drawing,.micro-diagram')))
            assert.deepEqual(await dialog.locator('text').evaluateAll(fontsAndInks), await svg.locator('text').evaluateAll(fontsAndInks), title);
          if (await dialog.evaluate(e => e.classList.contains('md-grade-grid'))) {
            const rows = await dialog.locator('[data-md-zone]').evaluateAll(gs => gs.map(g => [...g.querySelectorAll('text')].map(e => e.textContent)));
            assert.deepEqual(rows, [['A','I','1','4'], ['B','II','2','5','устарел'], ['C','III','1','—']]);
            const ok = await dialog.locator('[data-md-zone="1"]').evaluate(g => {
              const box = g.querySelector('.md-status-box').getBBox(), t = g.querySelector('.md-status').getBBox();
              const other = [...g.querySelectorAll('text:not(.md-status)')].map(e => e.getBBox());
              return !g.querySelector('path,line') && t.x >= box.x + 2 && t.x + t.width <= box.x + box.width - 2 &&
                other.every(r => r.x + r.width <= box.x - 2);
            });
            assert.ok(ok, 'An exclusion mark must not run through the grade or topic');
          }
          if (await dialog.locator('#large-jr-moodle-wire-title').count()) {
            const ok = await dialog.evaluate(svg => {
              const t = [...svg.querySelectorAll('text')].find(t => t.textContent === 'Выгрузить таблицу').getBBox();
              const b = [...svg.querySelectorAll('rect')].find(r => r.getAttribute('y') === '19').getBBox();
              return t.x >= b.x + 4 && t.x + t.width <= b.x + b.width - 4;
            });
            assert.ok(ok, 'Moodle export label touches the connector');
          }
          await page.keyboard.press('Escape');
          dialogs++;
        }
      }
    }
    await page.goto(base + 'index.html'); await page.evaluate(() => document.fonts.ready);
    const picks = page.locator('label.pm-pick');
    for (let i=0; i<await picks.count(); i++) {
      await picks.nth(i).evaluate(e => e.click());
      const drawing = page.locator('.pm-sheet:visible .pm-engraving svg');
      assert.equal(await drawing.count(), 1);
      assert.deepEqual(await drawing.evaluate(labels), [], 'Atlas sheet ' + (i + 1));
      atlas++;
    }
    assert.ok(figures >= 27 && states >= 49 && dialogs === states && atlas >= 10);
    console.log(width + 'px ' + theme + ': ' + figures + ' chapter figures, ' + states + ' selections, ' + dialogs + ' expanded views, ' + atlas + ' atlas sheets');
  } finally { await page.close(); }
}

(async () => {
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  let browser;
  try {
    browser = await chromium.launch(process.env.PV_CHROMIUM ? {executablePath: process.env.PV_CHROMIUM} : {});
    await Promise.all([[320,'light'],[390,'dark'],[1440,'light'],[1440,'dark']].map(([w,t])=>layout(browser,w,t)));
  } finally { await browser?.close(); server.close(); }
})().catch(err => { console.error(err); process.exitCode = 1; });
