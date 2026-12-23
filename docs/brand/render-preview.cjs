"use strict";
// Run from repository root after installing Playwright and its Chromium build.
const {chromium}=require("playwright");
const fs=require("node:fs");
const path=require("node:path");
(async()=>{
  const base=__dirname;
  const source=fs.readFileSync(path.join(base,"social-preview.html"),"utf8");
  function data(name){
    const type=name.endsWith(".png")?"image/png":"font/woff2";
    return "data:"+type+";base64,"+fs.readFileSync(path.join(base,name)).toString("base64");
  }
  const doc=source.replace(/src="(\.\.\/[^"]+)"/g,(_,n)=>'src="'+data(n)+'"')
    .replace(/url\((\.\.\/[^)]+)\)/g,(_,n)=>"url("+data(n)+")");
  const browser=await chromium.launch();
  try {
    const page=await browser.newPage({viewport:{width:1280,height:640}});
    await page.setContent(doc);
    await page.evaluate(async()=>{await document.fonts.ready;await Promise.all([...document.images].map(x=>x.decode()))});
    await page.screenshot({path:path.join(base,"social-preview.png")});
  } finally {await browser.close();}
})().catch(err=>{console.error(err);process.exitCode=1;});
