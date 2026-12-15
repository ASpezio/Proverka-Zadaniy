// Реальный переход «Журнал группы → Статистика». Расширяем только копию
// тестового журнала из ui_smoke, чтобы не менять данные остальных сценариев.
module.exports = async function journalLayout(browser, base) {
  for (const [width, height, dpi] of [[1320, 800, 1], [1024, 600, 1.25], [800, 480, 1.5]]) {
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: dpi, reducedMotion: "reduce" });
    const errors = [];
    page.on("pageerror", e => errors.push(e.message));
    page.setDefaultTimeout(8000);
    await page.route("**/api/state", async route => {
      const response = await route.fetch(), state = await response.json();
      Object.assign(state.settings, { look_style: dpi === 1 ? "notebook" : "liquid", font_size: 18 });
      await route.fulfill({ response, json: state });
    });
    await page.route("**/api/journal", async route => {
      const response = await route.fetch(), data = await response.json();
      const group = data.groups.find(g => g.name === "ИС-99");
      group.name = "Специалитет 31";
      group.topics.push({ code: "Экзамен", kind: "exam" });
      data.groups = [group];
      data.semesters = ["Первый семестр"];
      data.subjects = ["Информационные системы и технологии в профессиональной деятельности"];
      await route.fulfill({ response, json: data });
    });
    try {
      await page.goto(base);
      await page.click('[data-view="journal"]');
      await page.locator(".jt td.cell").first().waitFor();
      await page.click("#jAn");
      await page.locator(".js-kpi").waitFor();
      await page.evaluate(() => document.fonts.ready);
      await page.evaluate(() => {
        const box = document.querySelector(".js-modal");
        for (const node of box.querySelectorAll(".modal-head, .modal-foot, .an-filters, .modal-body, button:not(.modal-body *), select:not(.modal-body *)")) {
          const r = node.getBoundingClientRect(), m = box.getBoundingClientRect();
          if (r.left < Math.max(0, m.left) - 1 || r.right > Math.min(innerWidth, m.right) + 1 ||
              r.top < 0 || r.bottom > innerHeight + 1 || node.scrollWidth > node.clientWidth + 1) {
            throw Error("Статистика: за границей окна " + (node.id || node.className) + " при ширине " + innerWidth);
          }
        }
        const body = box.querySelector("#jsBody");
        body.scrollTop = body.scrollHeight;
        if (body.scrollTop < 1 || body.clientHeight < 100) throw Error("Тело статистики не прокручивается");
        body.scrollTop = 0;
        if (innerWidth === 800 && !Array.from(body.querySelectorAll(".js-table-scroll")).some(el => {
          el.scrollLeft = 50;
          return el.scrollLeft > 0;
        })) throw Error("Не прокручивается широкая таблица статистики");
      });
      await page.click('#jsKind [data-k="exam"]');
      await page.click('#jsKind [data-k="all"]');
      await page.click("#jsPick");
      await page.click("#pkOk");
      await page.click("#jsClose");
      await page.locator(".js-veil").waitFor({ state: "detached" });
      if (errors.length) throw Error(errors.join("\n"));
    } finally { await page.close(); }
  }
};
