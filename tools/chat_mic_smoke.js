"use strict";
// Actual Chromium capture/recorder with a synthetic device. Tauri IPC and speech
// transcription are mocked; this test never opens hardware or a speech service.
const { chromium }=require('playwright'),assert=require('node:assert/strict'),http=require('node:http'),fs=require('node:fs/promises'),path=require('node:path');
(async()=>{
 const ui=path.resolve(__dirname,'../ui'),server=http.createServer(async(req,res)=>{try{const file=path.resolve(ui,'.'+new URL(req.url,'http://localhost').pathname);if(!file.startsWith(ui+path.sep))throw Error();res.setHeader('content-type',({'.html':'text/html; charset=utf-8','.css':'text/css','.js':'text/javascript'})[path.extname(file)]||'application/octet-stream');res.end(await fs.readFile(file));}catch{res.writeHead(404).end();}});
 await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));let browser;const profile=await fs.mkdtemp(path.join(require('node:os').tmpdir(),'proverka-test-mic-'));
 try{browser=await chromium.launchPersistentContext(profile,{args:['--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream']});const page=await browser.newPage();page.setDefaultTimeout(7500);const errors=[];page.on('pageerror',e=>errors.push(String(e)));
 await page.route('**/*',route=>new URL(route.request().url()).hostname==='127.0.0.1'?route.continue():route.abort());
 await page.addInitScript(()=>{
  const audit=window.audit={captures:[],tracks:[],uploads:[],arms:0,micState:1};const md=navigator.mediaDevices,get=md.getUserMedia.bind(md);
  md.getUserMedia=async c=>{audit.captures.push(c);const stream=await get(c);audit.tracks.push(...stream.getTracks());return stream;};
  const thread={id:'thread',mode:'global',messages:[],refs:[],attachments:[]};let prefs=JSON.parse(sessionStorage.getItem('mock-stt')||'{"mode":"api","url":"","model":""}');
  window.__TAURI__={event:{listen:()=>Promise.resolve()},core:{invoke:async(cmd,p,opt)=>{
   if(cmd==='chat_transcribe'){
    const n=audit.uploads.length+1, clip={bytes:p.byteLength,headers:opt.headers,magic:[...p.slice(0,4)]};audit.uploads.push(clip);
    audit.active=(audit.active||0)+1;audit.maxActive=Math.max(audit.maxActive||0,audit.active);
    const audio=new AudioContext();try{clip.seconds=(await audio.decodeAudioData(p.slice().buffer)).duration;}finally{await audio.close();}
    if(audit.hold)await new Promise(resolve=>audit.release=()=>{audit.hold=false;resolve();});
    audit.active--;return JSON.stringify({text:audit.numbered?'Фраза '+n:'Проверка голоса'});
   }
   if(cmd!=='chat_bridge')throw Error('unexpected IPC '+cmd);const payload=JSON.parse(p.payload||'{}');let data={};switch(p.method){case 'chat_history_list':data={threads:[thread]};break;case 'chat_history_get':case 'chat_history_new':data=thread;break;case 'chat_prefs_get':data={retention_days:0};break;case 'shell':data={mic_state:audit.micState,contexts:[],theme:{}};break;case 'chat_stt_get':data=prefs;break;case 'chat_stt_set':prefs=payload;sessionStorage.setItem('mock-stt',JSON.stringify(prefs));data=prefs;break;case 'mic_arm':audit.arms++;break;default:throw Error('unexpected bridge '+p.method);}return JSON.stringify(data);
  }}};
 });
 const origin='http://127.0.0.1:'+server.address().port;await browser.grantPermissions(['microphone'],{origin});await page.goto(origin+'/chat.html');const q=s=>page.locator(s); const until=async(fn,arg,ms=12000)=>{const end=Date.now()+ms;while(Date.now()<end){if(await page.evaluate(fn,arg))return;await page.waitForTimeout(40);}throw Error('Timeout: '+String(fn)+'; status='+await q('#status').textContent());};await until(()=>!document.querySelector('#mic').disabled);assert.equal(await page.evaluate(()=>audit.captures.length),0);
 // Fresh/legacy empty prefs ask for a recognizer once; no listening or transfers.
 await q('#mic').click();assert.match(await q('#modalBody').innerText(),/Выберите способ один раз/);assert.equal(await q('#dictationMode').inputValue(),'api');await q('#modalOk').click();assert.match(await q('#modalBody [role=alert]').innerText(),/полный HTTPS/);assert.equal(await q('#modal').evaluate(d=>d.open),true);
 await q('#dictationMode').selectOption('windows');await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));
 await q('#mic').click();assert.match(await q('#modalBody').innerText(),/Microsoft/);await q('#modalOk').click();assert.equal(await q('#composer').evaluate(e=>e===document.activeElement),true);assert.equal(await page.evaluate(()=>audit.arms),0);
 await q('#sttSettings').click();await q('#dictationMode').selectOption('api');assert.equal(await page.evaluate(()=>audit.captures.length),0);
 await page.getByRole('button',{name:'Показать микрофоны'}).click();await until(()=>audit.tracks.length&&audit.tracks.every(t=>t.readyState==='ended'));let id=await q('#dictationDevice').evaluate(e=>[...e.options].find(o=>o.value)?.value);assert.ok(id,'virtual device must be enumerated');await q('#dictationDevice').selectOption(id);
 await page.getByRole('button',{name:'Проверить микрофон · 3 сек'}).click();await q('meter').waitFor({state:'visible'});await q('meter').waitFor({state:'hidden',timeout:8500});assert.equal(await page.evaluate(()=>audit.uploads.length),0);assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);
 await page.getByLabel('Адрес сервиса распознавания').fill('https://speech.example.test/v1/audio/transcriptions');await page.getByLabel('Модель распознавания').fill('fixture');await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));
 await page.reload();await until(()=>!document.querySelector('#mic').disabled);await q('#sttSettings').click();await until(()=>document.querySelector('#dictationDevice').options.length>1);assert.equal(await q('#dictationDevice').inputValue(),id);assert.equal(await page.evaluate(()=>audit.captures.length),0);
 // Headless Chromium may rotate all origin-scoped device IDs across reloads. The
 // saved selection must remain unchanged, not silently choose another device.
 const current=await page.evaluate(async()=>(await navigator.mediaDevices.enumerateDevices()).filter(d=>d.kind==='audioinput'&&!['default','communications'].includes(d.deviceId)));
 if(!current.some(d=>d.deviceId===id)){assert.match(await q('#dictationDevice option:checked').innerText(),/не виден/);id=current[0].deviceId;await q('#dictationDevice').selectOption(id);await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));}else await q('#modalCancel').click();
 // Cancelling the first external prompt must not even open the microphone.
 const pre=await page.evaluate(()=>audit.captures.length);await q('#mic').click();await q('#speechDelivery').waitFor();
 assert.match(await q('#modalBody').innerText(),/до остановки микрофона/);await q('#modalCancel').click();assert.equal(await page.evaluate(()=>audit.captures.length),pre);
 // Choose explicitly to use the old review-after-stop flow. Remembering this choice
 // does NOT consent to transferring any clip; the final review is still required.
 await q('#mic').click();await q('#speechDelivery').selectOption('batch');await q('#rememberSpeechChoice').check();await q('#modalOk').click();
 await until(()=>document.querySelector('#status').textContent.includes('Идёт запись'));await page.keyboard.press('Escape');
 const begin=async()=>{await q('#mic').click();await until(()=>document.querySelector('#status').textContent.includes('Идёт запись'));await page.waitForTimeout(600);};
 // The native host sends this fixed notification on hide/minimize, not on normal blur.
 await begin();await page.evaluate(()=>window.PvChatHost.hidden());await until(()=>audit.tracks.every(t=>t.readyState==="ended"));
 assert.equal(await page.evaluate(()=>audit.uploads.length),0);assert.equal(await page.evaluate(()=>record),null);
 await begin();assert.deepEqual(await page.evaluate(()=>audit.captures.at(-1)),{audio:{deviceId:{exact:id}},video:false});await page.keyboard.press('Escape');assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);assert.equal(await page.evaluate(()=>audit.uploads.length),0);
 await begin();await q('#mic').click();await q('#modal[open]').waitFor();assert.match(await q('#modalBody').innerText(),/speech.example.test/);assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);await q('#modalCancel').click();await until(()=>document.querySelector('#status').textContent.includes('удалена без отправки'));assert.equal(await page.evaluate(()=>audit.uploads.length),0);
 await begin();await q('#mic').click();await q('#modalOk').click();await until(()=>document.querySelector('#composer').value.includes('Проверка голоса'));const upload=await page.evaluate(()=>audit.uploads[0]);assert.ok(upload.bytes>0);assert.equal(upload.headers['x-stt-consent'],'yes');assert.ok(!JSON.stringify(upload).includes(id));assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);
 await q('#sttSettings').click();await page.getByLabel('Адрес сервиса распознавания').fill('http://127.0.0.1:8000/v1/audio/transcriptions');await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));
 await begin();await q('#mic').click();await until(()=>document.querySelector('#status').textContent.includes('Расшифровка готова')&&audit.uploads.length===2);assert.equal(await page.evaluate(()=>audit.uploads[1].headers['x-stt-consent']),'no');assert.equal(await q('#modal').evaluate(d=>d.open),false);
 // The source is unplugged during recording: never send even a partial result.
 await begin();await page.evaluate(()=>audit.tracks.at(-1).dispatchEvent(new Event('ended')));await until(()=>document.querySelector('#status').textContent.includes('отключён во время записи'));assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);assert.equal(await page.evaluate(()=>audit.uploads.length),2);
 await page.evaluate(()=>localStorage.setItem('pv.chat.audio-input.v1','no-such-device'));await q('#mic').click();await until(()=>/Выбранный микрофон больше не доступен|Микрофон не найден/.test(document.querySelector('#status').textContent));assert.equal(await page.evaluate(()=>audit.captures.at(-1).audio.deviceId.exact),'no-such-device');assert.equal(await page.evaluate(()=>audit.uploads.length),2);
 // Probe closed during OS permission prompt must release a late stream and not upload it.
 await q('#sttSettings').click();await q('#dictationDevice').selectOption('');await page.evaluate(()=>{const md=navigator.mediaDevices,previous=md.getUserMedia.bind(md);md.getUserMedia=async c=>{await new Promise(r=>window.finishPermission=r);return previous(c);};});await page.getByRole('button',{name:'Проверить микрофон · 3 сек'}).click();await until(()=>!!window.finishPermission);await q('#modalCancel').click();const trackCount=await page.evaluate(()=>audit.tracks.length);await page.evaluate(()=>window.finishPermission());await until(n=>audit.tracks.length>n&&audit.tracks.every(t=>t.readyState==='ended'),trackCount);assert.equal(await page.evaluate(()=>audit.uploads.length),2);
 await page.evaluate(()=>{localStorage.removeItem('pv.chat.audio-input.v1');navigator.mediaDevices.getUserMedia=async()=>{throw new DOMException('Denied','NotAllowedError');};});await q('#mic').click();await until(()=>document.querySelector('#status').textContent.includes('Конфиденциальность и безопасность'));assert.equal(await page.evaluate(()=>audit.uploads.length),2);
 // Re-open with a clean capture implementation. Use real media containers and
 // a deterministic recognizer; no fixture knows the user's voice or device.
 await page.reload();await until(()=>!document.querySelector('#mic').disabled);await page.evaluate(()=>{audit.numbered=true;});
 await q('#composer').fill('До записи');await begin();
 await until(()=>document.querySelector('#composer').value.includes('Фраза 1'));
 assert.ok(await q('#mic').evaluate(el=>el.classList.contains('recording')));
 await q('#composer').press('End');await q('#composer').pressSequentially('!'); // manual edit between chunks
 await until(()=>document.querySelector('#composer').value.includes('Фраза 2'));
 assert.ok(await q('#mic').evaluate(el=>el.classList.contains('recording')));
 await page.waitForTimeout(500);await q('#mic').click();await until(()=>document.querySelector('#status').textContent.includes('Расшифровка готова'));
 assert.equal(await q('#composer').inputValue(),'До записи Фраза 1! Фраза 2 Фраза 3');
 assert.equal(await page.evaluate(()=>audit.uploads.every(c=>c.seconds>0&&c.magic.join(',')==='26,69,223,163')),true,'each clip must have its own EBML header and decode independently');
 assert.equal(await page.evaluate(()=>audit.maxActive),1);
 // Cancel after one request was submitted: its response must not change the
 // draft (including manual typing) or start the next request.
 await page.evaluate(()=>audit.hold=true);await begin();await until(()=>typeof audit.release==='function');
 await q('#composer').press('End');await q('#composer').pressSequentially('?');const before=await q('#composer').inputValue();
 await page.keyboard.press('Escape');await page.evaluate(()=>audit.release());await until(()=>!audit.active);
 assert.equal(await q('#composer').inputValue(),before);assert.equal(await page.evaluate(()=>audit.uploads.length),4);
 // The service was explicitly chosen for LIVE external processing; remember
 // only this configured URL+model, not the next model or provider.
 const remote='https://speech.example.test/v1/audio/transcriptions';
 const prefs=async(url,model)=>{await q('#sttSettings').click();await page.getByLabel('Адрес сервиса распознавания').fill(url);await page.getByLabel('Модель распознавания').fill(model);await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));};
 await prefs(remote,'FixtureA');await q('#mic').click();await q('#speechDelivery').waitFor();await q('#rememberSpeechChoice').check();await q('#modalOk').click();
 await until(()=>document.querySelector('#composer').value.includes('Фраза 5'));assert.equal(await page.evaluate(()=>audit.uploads.at(-1).headers['x-stt-consent']),'yes');
 await page.keyboard.press('Escape');await begin();await page.keyboard.press('Escape');await prefs(remote,'FixtureB');
 await q('#mic').click();await q('#speechDelivery').waitFor();await q('#modalCancel').click();assert.equal(await page.evaluate(()=>audit.uploads.length),5);
 // Web Speech provides revisable intermediate hypotheses. They appear in the
 // composer directly, are not duplicated on final, and do not overwrite an edit.
 await page.evaluate(()=>{window.SpeechRecognition=class{constructor(){window.fixtureSpeech=this;}start(){this.onaudiostart?.();}stop(){this.onend?.();}abort(){this.onend?.();}};});
 await q('#sttSettings').click();await q('#dictationMode').selectOption('web');await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));
 await q('#composer').fill('');await q('#mic').click();await q('#modalOk').click();await until(()=>!!window.fixtureSpeech);
 assert.equal(await page.evaluate(()=>window.fixtureSpeech.interimResults),true);
 const speak=async(parts)=>page.evaluate(parts=>fixtureSpeech.onresult({resultIndex:0,results:parts.map(([text,done])=>Object.assign([{transcript:text}],{isFinal:done}))}),parts);
 await speak([['Проба',false]]);assert.equal(await q('#composer').inputValue(),'Проба');
 await speak([['Пробуем',false]]);assert.equal(await q('#composer').inputValue(),'Пробуем');
 await speak([['Пробуем',true]]);await speak([['Пробуем',true]]);assert.equal(await q('#composer').inputValue(),'Пробуем');
 await speak([['Пробуем',true],['Вторая',false]]);await q('#composer').fill('Пробуем! Моя правка');await speak([['Пробуем',true],['Вторая фраза',true]]);
 assert.equal(await q('#composer').inputValue(),'Пробуем! Моя правка');await q('#mic').click();assert.equal(await page.evaluate(()=>audit.uploads.length),5);
 // A normal stop on an engine that never emits a final must retain the last
 // visible draft hypothesis; cancellation must not roll back a manual edit.
 await q('#mic').click();await q('#modalOk').click();await until(()=>document.querySelector('#mic').classList.contains('recording'));
 await speak([['На паузе',false]]);await q('#mic').click();assert.ok((await q('#composer').inputValue()).endsWith('На паузе'));
 // Slow provider: a single blocked request may queue three *complete* clips.
 // Stop the mic and drain rather than dropping the fourth clip or recording
 // indefinitely. The transport must never become concurrent.
 await q('#sttSettings').click();await q('#dictationMode').selectOption('api');await page.getByLabel('Адрес сервиса распознавания').fill('http://127.0.0.1:8000/v1/audio/transcriptions');await q('#modalOk').click();await until(()=>document.querySelector('#status').textContent.includes('сохранены'));
 await page.evaluate(()=>{audit.hold=true;delete audit.release;});await q('#composer').fill('');await begin();
 await until(()=>typeof audit.release==='function');await until(()=>document.querySelector('#status').textContent.includes('не успевает'),null,26000);
 assert.equal(await page.evaluate(()=>audit.tracks.every(t=>t.readyState==='ended')),true);assert.equal(await page.evaluate(()=>audit.uploads.length),6);
 await page.evaluate(()=>audit.release());await until(()=>document.querySelector('#status').textContent.includes('Все принятые фрагменты обработаны'));
 assert.equal(await q('#composer').inputValue(),'Фраза 6 Фраза 7 Фраза 8 Фраза 9');assert.equal(await page.evaluate(()=>audit.maxActive),1);
 assert.deepEqual(errors,[]);
 console.log('OK: Windows voice typing, no automatic capture, real synthetic input list/exact device + persistence, meter cleanup, one-click recording, local no-prompt, cloud consent after stop, discarded captures, draft transcript, absent/disconnected device (no fallback), late/denied permission, inline setup validation, real standalone clips before stop, natural/final flush, edits/order/cancel, scoped external live choice, interim/final Web Speech.');
 }finally{if(browser)await browser.close();await fs.rm(profile,{recursive:true,force:true});await new Promise(r=>server.close(r));}
})().catch(err=>{console.error(err);process.exitCode=1;});
