"use strict";
// Пауза между реальным запросом по нажатию и доставкой ответа в UI.
module.exports = async function holdResponse(page, target, method) {
  const url = "**/api/" + method;
  let capture;
  const intercepted = new Promise(resolve => { capture = resolve; });
  await page.route(url, route => capture(route), {times:1});
  const [route] = await Promise.all([intercepted, page.waitForRequest(url), page.click(target)]);
  const response = await route.fetch();
  return async (reply = {response}) => {
    const ready = page.waitForResponse(r => r.request() === route.request());
    await route.fulfill(reply);
    await (await ready).finished();
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
  };
};
