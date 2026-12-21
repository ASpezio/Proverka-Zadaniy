// Native devserver import dialog and post-import semester map; entirely synthetic workbook.
const { chromium }=require('playwright'),assert=require('node:assert/strict'),fs=require('fs'), os=require('os'),path=require('path');
(async()=>{
 const dir=fs.mkdtempSync(path.join(os.tmpdir(),'j231-e2e-')); const servers=require(process.cwd()+'/tools/audit_smoke_server')(); let browser;
 try {
 const file=path.join(dir,"fixture.xlsx");
 require("node:child_process").execFileSync(process.env.PYTHON || (process.platform==="win32"?"python":"python3"), ["-c", `
import sys, zipfile
from xml.sax.saxutils import escape
rows = [
 ["1 семестр 2026/2027",None,None,None,None,None,"2 семестр 2026/2027"],
 ["№","Студент","ПР1","Итоговый тест за семестр","Зачёт за семестр (+/-)",None,"ПР1","Дополнение","Итоговый тест за семестр","Зачёт за семестр (+/-)"],
 ["1","Иванова Анна","5","5","+",None,"3","4","5","-"]
]
sheet="<worksheet><sheetData>"
for i,row in enumerate(rows,1):
 sheet+=f'<row r="{i}">'
 for k,v in enumerate(row):
  if v is None:continue
  addr=f'{chr(65+k)}{i}'
  style=1 if addr=="D3" else 2 if addr=="I3" else 0
  sheet+=f'<c r="{addr}" s="{style}" t="inlineStr"><is><t>{escape(v)}</t></is></c>'
 sheet+='</row>'
with zipfile.ZipFile(sys.argv[1],"w",zipfile.ZIP_DEFLATED) as z:
 z.writestr("xl/workbook.xml", '<workbook xmlns:r="r"><sheets><sheet name="Журнал" sheetId="1" r:id="w"/></sheets></workbook>')
 z.writestr("xl/_rels/workbook.xml.rels", '<Relationships><Relationship Id="w" Target="worksheets/sheet.xml"/></Relationships>')
 z.writestr("xl/styles.xml", '<styleSheet><fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FFFFFF00"/></patternFill></fill><fill><patternFill patternType="solid"><fgColor rgb="FFC6EFCE"/></patternFill></fill></fills><cellXfs><xf fillId="0"/><xf fillId="1"/><xf fillId="2"/></cellXfs></styleSheet>')
 z.writestr("xl/worksheets/sheet.xml",sheet+'</sheetData><mergeCells><mergeCell ref="A1:E1"/><mergeCell ref="G1:J1"/></mergeCells></worksheet>')
`,file]);
 const {api,base}=await servers.server(dir);let group='Тест',subject='ИТ',student='Иванова Анна',first='1 семестр 2026/27',second='2 семестр 2026/27';
 const mut=async(target,params)=>{const p=await api("operation_preview",{target,params});return api("operation_apply",{target,params,revision:p.revision})};
 await api('set_settings',{settings:{onboarded:true,updates:{mode:"manual"}, animations:false}});
 await mut('journal_roster',{group,names:[student]});
 await api('journal_topic',{group,code:'Готовая работа',topic:{kind:"work",subject,semester:first}});
 await api('set_settings',{settings:{attestation_rules:{[subject]:{kind:"credit",academic_year:"2026/2027",semesters:[{semester:first},{semester:second}]}}}});
 browser=await chromium.launch();const page=await browser.newPage({viewport:{width:1350,height:910},reducedMotion:"reduce"});page.setDefaultTimeout(7500);let errors=[];page.on('pageerror',e=>errors.push(e.message));
 await page.goto(base);await page.locator('[data-view="journal"]').click();await page.locator('#jTopics').waitFor();
 page.once('dialog',d=>d.accept(file));await page.locator('#jImp').click();
 await page.locator('#jiSubject').selectOption(subject);
 const sem=page.locator('[data-ji-sem="Журнал!H2"]');await sem.waitFor();assert.equal(await sem.inputValue(),second);await sem.selectOption(first);
 await page.waitForFunction(()=>document.querySelector('[data-ji-sem="Журнал!H2"]')?.value==='1 семестр 2026/27');
 await page.locator('#jiOk').click();await page.locator('.ask-veil.on [data-a="1"]').click();await page.locator('#jiOk').waitFor({state:'detached'});
 const read=async()=> (await api('journal')).groups.find(g=>g.name===group);let g=await read();
 const grade=(g,s,term)=>{const t=g.topics.find(t=>(t.code_label||t.code)===s && t.semester===term);return t?g.students[0].cells[t.code]?.grade:undefined};
 assert.equal(grade(g,'ПР1',first),5);assert.equal(grade(g,'ПР1',second),3);
 assert.equal(grade(g,'Дополнение',first),4);assert.equal(grade(g,'Итоговый тест за семестр',first),undefined);assert.equal(grade(g,'Итоговый тест за семестр',second),5);
 assert.equal(g.students[0].attestations[0].semesters[0].manual_credit,true);
 await page.locator('#jSemesterMap').click();await page.locator('[data-jm-code="Дополнение"]').selectOption(second);await page.locator('#jmSave').click();await page.locator('#jmSave').waitFor({state:'detached'});
 g=await read();assert.equal(grade(g,'Дополнение',second),4);assert.equal(grade(g,'Дополнение',first),undefined);
 await page.locator('#jSemesterMap').click();await page.locator('[data-jm-code="ПР1"]').selectOption(second);await page.locator('#jmSave').click(); await page.getByText('оценки не перенесены',{exact:false}).last().waitFor();
 g=await read();assert.equal(grade(g,'ПР1',first),5);assert.equal(grade(g,'ПР1',second),3);assert.deepEqual(errors,[]);
 console.log("PASS: real import dialog, per-column assignment, identical headers, manual +, green and yellow test grades, post-import reassignment, collision rollback");
 }finally{await browser?.close();await servers.close();fs.rmSync(dir,{recursive:true,force:true})}
})().catch(e=>{console.error(e);process.exitCode=1;});
