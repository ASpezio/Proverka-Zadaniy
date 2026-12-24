// Real controls + Rust backend with a loopback-only fake Ollama. No keys/student files.
"use strict";
const assert=require("node:assert/strict"),fs=require("node:fs"),os=require("node:os"),path=require("node:path"),http=require("node:http");
const {once}=require("node:events"),{chromium}=require("playwright"),testServers=require("./audit_smoke_server");
(async()=>{
  const tmp=fs.mkdtempSync(path.join(os.tmpdir(),"pv-prepare-")), calls=[], testServersGroup=testServers();
  let browser,system,successful=false;
  async function picture(page,name) {
    if(!process.env.PV_EVIDENCE_DIR)return;
    fs.mkdirSync(process.env.PV_EVIDENCE_DIR,{recursive:true});
    await page.locator(".modal-veil.on .modal").last().screenshot({path:path.join(process.env.PV_EVIDENCE_DIR,name),animations:"disabled",type:"png"});
  }
  const fake=http.createServer(async(req,res)=>{
    let raw=""; for await(const chunk of req)raw+=chunk;
    const body=raw?JSON.parse(raw):{},msgs=body.messages||[];calls.push({url:req.url,body});
    res.setHeader("Content-Type","application/json");res.setHeader("Connection","close");
    if(req.url==="/api/tags")return res.end(JSON.stringify({models:[{name:"учебный-стенд:vision"}]}));
    if(req.url==="/api/chat"){
      const test=msgs.some(m=>m.content.includes("готов?"));
      const answer=test?(successful?"Готов":""):msgs.some(m=>m.images)?"Учебный пример виден.":JSON.stringify({grade:5,completeness:100,summary:"Учебная проверка",tasks:[],errors:[],rubric:[]});
      return res.end(JSON.stringify({done:true,message:{role:"assistant",content:answer}}));
    }
    res.end("{}");
  });
  try{
    fake.listen(0,"127.0.0.1");await once(fake,"listening");
    const dir=path.join(tmp,"profile"), url="http://127.0.0.1:"+fake.address().port;
    system=await testServersGroup.server(dir);
    await system.api("set_settings",{settings:{onboarded:true,updates:{mode:"manual"},active_provider:"saved",providers:[{id:"saved",name:"Прежняя",kind:"ollama",base_url:"http://127.0.0.1:10191",model:"old"}],animations:false,sound:false,cache_results:false,concurrency:1,double_check:{enabled:false},mode:"direct"}});
    browser=await chromium.launch({executablePath:process.env.CHROMIUM ||process.env.PV_CHROMIUM ||undefined});
    const page=await browser.newPage({viewport:{width:1366,height:1260},deviceScaleFactor:1.5,reducedMotion:"reduce"});page.setDefaultTimeout(15000);await page.goto(system.base);await page.locator('[data-view="model"]').click();await page.locator("#modelSetup").click();
    for(const [k,host] of [["openai","https://api.openai.com/v1"],["anthropic","https://api.anthropic.com"]]){
      await page.locator('[data-profile="'+k+'"]').click();assert.equal(await page.locator("#msUrl").inputValue(),host);assert.equal(await page.locator("#msKey").getAttribute("type"),"password");await page.locator("#msBack").click();
    }
    await page.locator('[data-profile="ollama"]').click();await page.locator("#msUrl").fill("https://example.invalid");await page.locator("#msList").click();assert.match(await page.locator("#msStatus").innerText(),/этого ПК/);
    await page.locator("#msUrl").fill(url);await page.locator("#msList").click();await page.locator("#msTest").click();await page.waitForFunction(()=>document.querySelector("#msStatus")?.textContent.includes("не вернула текст"));
    assert.equal(await page.locator("#msSave").isDisabled(),true);assert.equal((await system.api("state")).settings.active_provider,"saved");
    successful=true;await page.locator("#msTest").click();await page.waitForFunction(()=>document.querySelector("#msSave")?.disabled===false);await picture(page,"provider-wizard.png");await page.locator("#msSave").click();
    await page.waitForSelector("#msSave",{state:"detached"});
    const st=(await system.api("state")).settings;assert(st.providers.some(p=>p.id==="saved"));assert.equal(st.providers.find(p=>p.id===st.active_provider).model,"учебный-стенд:vision");
    assert(calls.filter(c=>c.url==="/api/chat").every(c=>!c.body.messages.some(m=>m.images)));
    const pic=path.join(tmp,"Учебный лист.png");
    const original=Buffer.from(await page.evaluate(()=>{
      // Invented worksheet in a sideways "camera" frame, not a student's work.
      const sheet=document.createElement("canvas");sheet.width=900;sheet.height=600;const g=sheet.getContext("2d");
      g.fillStyle="#d7d2ca";g.fillRect(0,0,900,600);g.fillStyle="#faf8ef";g.fillRect(18,16,864,568);
      g.strokeStyle="#dbe1dc";g.lineWidth=1;g.beginPath();for(let x=28;x<874;x+=22){g.moveTo(x,24);g.lineTo(x,578);}for(let y=32;y<578;y+=22){g.moveTo(24,y);g.lineTo(876,y);}g.stroke();
      g.fillStyle="#354254";g.font="bold 33px sans-serif";g.fillText("Практическая работа",65,97);g.font="19px sans-serif";g.fillText("Геометрия   /   Площадь прямоугольного треугольника",65,138);
      g.strokeStyle="#2e456f";g.lineWidth=4;g.lineJoin="round";g.lineCap="round";g.beginPath();g.moveTo(120,432);g.lineTo(122,225);g.lineTo(385,430);g.closePath();g.stroke();
      g.lineWidth=2;g.strokeRect(121,410,20,20);g.fillStyle="#28446b";g.font="italic 29px serif";g.fillText("A",94,462);g.fillText("B",105,211);g.fillText("C",395,440);g.fillText("6 см",49,335);g.fillText("8 см",225,470);
      g.font="italic 32px serif";g.fillText("S = ½ · a · b",470,276);g.fillText("S = ½ · 6 · 8",470,349);g.fillText("S = 24 см²",470,424);g.strokeStyle="#ad6357";g.lineWidth=2;g.beginPath();g.moveTo(474,438);g.quadraticCurveTo(562,441,648,436);g.stroke();
      g.fillStyle="#52626a";g.font="18px sans-serif";g.fillText("Учебный пример · персональных данных нет",67,547);
      const c=document.createElement("canvas");c.width=600;c.height=900;const r=c.getContext("2d");r.translate(0,900);r.rotate(-Math.PI/2);r.drawImage(sheet,0,0);return c.toDataURL("image/png").split(",")[1];}),"base64");fs.writeFileSync(pic,original);
    const add=await system.api("add_paths",{kind:"works",paths:[pic],free_check:true});assert.equal(add.added_ids.length,1);const id=add.added_ids[0];
    await page.reload();await page.locator('[data-view="works"]').click();await page.locator("tr.row").filter({hasText:"Учебный лист"}).locator("td").nth(1).click();
    await page.locator("#prepareWorkPhoto").click();await page.waitForFunction(()=>document.querySelector("#peSave")?.disabled===false);
    if(process.env.PV_EVIDENCE_DIR) {
      await page.locator('[data-edge="left"]').fill("3");await page.locator('[data-edge="right"]').fill("3");await page.locator("#peContrast").fill("115");await page.locator("#peRotate").click();
      await picture(page,"handwritten-photo-editor.png");await page.locator('[data-edge="right"]').fill("0");for(let i=0;i<3;i++)await page.locator("#peRotate").click();
    }
    await page.locator('[data-edge="left"]').fill("50");await page.locator("#peContrast").fill("130");await page.locator("#peRotate").click();
    assert.match(await page.locator("#peSize").innerText(),/900 × 300/);
    const jpeg=await page.locator("#peView").evaluate(c=>c.toDataURL("image/jpeg",.92));
    const orig=await system.api("edit_photo_source",{id,page:0});await page.locator("#peSave").click();await page.locator("#peSave").waitFor({state:"detached"});
    const check=async()=>{const r=await system.api("work_image",{id,page:0,preview:true});assert.equal(r.src,jpeg);};
    await check();assert.deepEqual(fs.readFileSync(pic),original);
    await assert.rejects(system.api("edit_photo_page",{id,page:0,revision:orig.revision,page_key:orig.page_key,reset:true}),/изменилась/);
    await page.locator("#prepareWorkPhoto").click();await page.waitForFunction(()=>document.querySelector("#peReset")?.disabled===false);
    await page.locator("#peReset").click();await page.locator("#peReset").waitFor({state:"detached"});assert.equal((await system.api("work_image",{id,page:0,preview:true})).src,"data:image/png;base64,"+original.toString("base64"));
    await page.locator("#prepareWorkPhoto").click();await page.waitForFunction(()=>document.querySelector("#peSave")?.disabled===false);
    await page.locator('[data-edge="left"]').fill("50");await page.locator("#peContrast").fill("130");await page.locator("#peRotate").click();await page.locator("#peSave").click();await page.locator("#peSave").waitFor({state:"detached"});
    await system.stop();system=await testServersGroup.server(dir);const current=(await system.api("state")).works.find(w=>w.name==="Учебный лист.png").id;
    assert.equal((await system.api("work_image",{id:current,page:0,preview:true})).src,jpeg);
    const options={session:true,settings:false,looks:false,curriculum:false,journal:false,results:false,encrypt:false};
    for (const files of [false,true]) {
      const filename=path.join(tmp,"transfer-"+Number(files)+".proverka");
      await system.api("export_all",{path:filename,parts:{...options,files}});
      assert.equal(fs.readFileSync(filename).includes(Buffer.from("prepared/")),files,"pack without originals must not carry the crop");
      if(files){
        const receiver=await testServersGroup.server(path.join(tmp,"fresh-profile"));
        const received=await receiver.api("import_all",{path:filename,parts:{...options,files}});
        assert.equal((await receiver.api("work_image",{id:received.works[0].id,page:0,preview:true})).src,jpeg);
        const copy=received.works[0], receipt=await receiver.api("edit_photo_source",{id:copy.id,page:0});
        fs.appendFileSync(copy.path,"fixture-revision-changed");
        await assert.rejects(receiver.api("edit_photo_page",{id:copy.id,page:0,revision:receipt.revision,page_key:receipt.page_key,reset:true}),/изменились/);
        await receiver.stop();
      }
    }
    const ids=[current],plan=await system.api("check_privacy",{action:"start_check",ids}); await system.api("start_check",{ids,privacy_proof:plan.proof});
    for(let i=0;i<150&&!calls.some(c=>c.body.messages?.some(m=>m.images));i++)await new Promise(r=>setTimeout(r,100));
    const wires=calls.flatMap(c=>(c.body.messages||[]).flatMap(m=>m.images||[]));
    assert.deepEqual(wires,[jpeg.split(",")[1]]);assert.deepEqual(fs.readFileSync(pic),original);
    const welcome=await testServersGroup.server(path.join(tmp,"first-run"));
    await welcome.api("set_settings",{settings:{onboarded:false,updates:{mode:"manual"}}});
    await page.goto(welcome.base+"/?firstrun=1");await page.locator("#frOk").click();await page.locator("#frModelSetup").click();
    await page.locator('[data-profile="ollama"]').click();assert.equal(await page.locator("#msUrl").inputValue(),"http://localhost:11434");
    await welcome.stop();
    console.log("OK — first-run + settings entry, 3 provider profiles; invalid host and failed probe do not write; explicit save preserves prior profile; real UI crop/rotate/contrast, reset, stale guard, restart, originals-only transfer and exact OCR bytes.");
  }finally{if(browser)await browser.close();await testServersGroup.close();fake.close();fs.rmSync(tmp,{recursive:true,force:true});}
})().catch(e=>{console.error(e);process.exitCode=1;});
