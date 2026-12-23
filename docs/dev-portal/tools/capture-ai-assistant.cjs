/* Optional capture helper for the published handbook, not a website dependency.
 * Run from repository root with a built devserver, an installed Playwright Chromium,
 * and no live personal data. Only the ephemeral loopback fixture below is used.
 * The fixture reply proves the UI flow, not any real model's reasoning ability. */
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const {once} = require('node:events');
const {chromium} = require('playwright');
const servers = require('../../../tools/audit_smoke_server')();
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'proverka-doc-chat-'));
const out = path.resolve('docs/screenshots');
const question = 'Проверь расчёт скидки в этой работе. Какой вопрос задать на защите?';
const replyTemplate = [
  '### Проверка расчёта',
  '1. Скидка: 1 200 × 0,10 = **120 ₽**.',
  '2. К оплате: 1 200 − 120 = **1 080 ₽**.',
  '',
  'В работе: [[SOURCE_ID|Итоговая цена: 1080 руб.]]',
  '',
  '**Вопрос для защиты:** как изменится итоговая цена, если скидку увеличить до 15 %?',
].join('\n');
let calls = 0;
const mock = http.createServer(async(req,res) => {
  const body = []; for await (const chunk of req) body.push(chunk);
  if(req.method !== 'POST') { res.setHeader('content-type','application/json');return res.end(JSON.stringify({data:[{id:'учебный-стенд'}]})); }
  const payload = JSON.parse(Buffer.concat(body));
  const items = JSON.stringify(payload.messages || []);
  if(!items.includes(question) || !items.includes('1080 руб.')) {res.statusCode=422;return res.end('unexpected example');}
  const prompt = payload.messages.findLast(m=>m.role==='user')?.content;
  const rawSources = typeof prompt==='string' && prompt.split('НЕДОВЕРЕННЫЕ ИСТОЧНИКИ JSON:\n')[1]?.split('\n\nКонец данных.')[0];
  const source = rawSources && JSON.parse(rawSources).find(s=>s.text.includes('Итоговая цена: 1080 руб.'));
  if(!source || !/^S\d+$/.test(source.id)) {res.writeHead(422).end('expected explicit source missing');return;}
  const reply=replyTemplate.replace('SOURCE_ID',source.id);
  calls++;
  if(payload.stream) {
    res.setHeader('content-type','text/event-stream');
    res.end('data: '+JSON.stringify({choices:[{delta:{content:reply},finish_reason:'stop'}],usage:{prompt_tokens:150,completion_tokens:65,total_tokens:215}})+'\n\ndata: [DONE]\n\n');
  } else {
    res.setHeader('content-type','application/json');res.end(JSON.stringify({choices:[{message:{role:'assistant',content:reply},finish_reason:'stop'}],usage:{prompt_tokens:150,completion_tokens:65,total_tokens:215}}));
  }
});
(async()=>{
 let browser;
 try {
  mock.listen(0,'127.0.0.1');await once(mock,'listening');
  const {base,api}=await servers.server(path.join(temp,'profile'));
  const provider={id:'demo-chat',kind:'llamacpp',name:'Учебный стенд',model:'учебный-стенд',base_url:`http://127.0.0.1:${mock.address().port}/v1`,retries:0,timeout:10};
  await api('set_settings',{settings:{onboarded:true,updates:{mode:'manual'},providers:[provider],active_provider:provider.id,sound:false,animations:false,look_style:'notebook'}});
  const work=path.join(temp,'Примерова Алина Вариант 1.txt');
  fs.writeFileSync(work,'Практическая работа. Скидки и проценты.\nЦена — 1200 руб. Скидка — 10 %.\nСумма скидки: 120 руб. Итоговая цена: 1080 руб.');
  const added=await api('add_paths',{kind:'works',paths:[work],group:'Учебная группа',free_check:true});assert.equal(added.added_ids?.length,1);
  browser=await chromium.launch();const ctx=await browser.newContext({viewport:{width:1360,height:840},deviceScaleFactor:1.5,reducedMotion:'reduce'});
  const main=await ctx.newPage();await main.goto(base); await main.locator('[data-view="works"]').click();
  const button=main.locator('#chatGlobalBtn');await button.waitFor();await main.getByText('Примерова Алина Вариант 1.txt',{exact:false}).first().waitFor({timeout:8000});
  await main.evaluate(()=>document.fonts.ready);await main.screenshot({path:path.join(out,'ai-assistant-workspace.png')});
  const entry = await main.locator('#chatGlobalBtn').boundingBox();
  assert(entry && entry.width>100 && entry.height>15);
  await main.screenshot({path:path.join(out,'ai-assistant-entry.png'),clip:{x:entry.x-5,y:entry.y-5,width:entry.width+10,height:entry.height+10}});
  const [chat]=await Promise.all([main.waitForEvent('popup'),button.click()]);await chat.setViewportSize({width:840,height:700});
  await chat.locator('#composer').waitFor();await chat.locator('#mentionButton').click();await chat.locator('#entityQuery').fill('Примерова');
  await chat.locator('#entityList button').filter({hasText:'Примерова'}).first().click();
  await chat.locator('#composer').fill(question);await chat.locator('#send').click();
  await chat.locator('#modalOk').click();await chat.getByRole('heading', {name:'Проверка расчёта'}).waitFor();
  await chat.waitForFunction(()=>document.querySelector('#stop').hidden&&document.querySelector('#status').textContent.includes('Ответ'));
  assert(await chat.locator('#messages .chat-md ol li').count()===2);assert(await chat.locator('#messages .chat-md strong').filter({hasText:'1 080 ₽'}).count()===1);
  const badge=chat.locator('#messages button.chat-cite-badge');assert.equal(await badge.count(),1,await chat.locator('#messages .chat-md').innerText());await badge.click();await chat.locator('#messages details[open] q').filter({hasText:'Итоговая цена: 1080 руб.'}).waitFor();await chat.locator('#messages details[open] summary').click();
  await chat.evaluate(()=>document.fonts.ready);await chat.locator('#messages details summary').blur();await chat.locator('#messages').evaluate(box=>{box.scrollTop=0;});
  const box=await chat.locator('#messages').boundingBox(), first=await chat.getByText(question,{exact:true}).boundingBox(), last=await chat.locator('#messages .chat-sources summary').boundingBox();assert(box&&first&&last&&first.y>=box.y-1&&last.y+last.height<=box.y+box.height+1,'Keep both the question and its source visible.');await chat.screenshot({path:path.join(out,'ai-assistant-conversation.png')});
  assert.equal(calls,1);console.log('Captured real UI + verified selected work, real message, fixture reply and no external model.');
 } finally {if(browser)await browser.close();await servers.close();await new Promise(r=>mock.close(r));fs.rmSync(temp,{recursive:true,force:true});}
})().catch(err=>{console.error(err);process.exitCode=1;});
