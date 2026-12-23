// Reproducible, generated ten-year sample. Measures the rehearsal, not SQL queries.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const os = require("node:os");
const { performance } = require("node:perf_hooks");

(async () => {
  const temp = fs.mkdtempSync(path.join(os.tmpdir(), "pv-jr-volume-"));
  const {server, close} = require("./audit_smoke_server")();
  try {
    const entries = [];
    for (let year=0; year<10; year++) for (let group=0; group<4; group++)
      for (let student=0; student<25; student++) for (let pr=1; pr<=30; pr++)
        entries.push({group:`УЧЕБНЫЙ-${year}-${group}`,student:`Студент ${student}`,code:`ПР ${pr}`,
          grade:2+(student+pr)%4,comment:"Синтетическое замечание",date:1700000000+year*30000000+pr,file:"вручную"});
    const journal=path.join(temp,"journal.json");
    fs.writeFileSync(journal,JSON.stringify({entries}));
    fs.writeFileSync(path.join(temp,"session.json"),'{"works":[],"tasks":[]}');
    const {api}=await server(temp);
    // Daily backup during normal application start may reserialize the seed.
    // Compare the committed snapshot at the moment the user presses the button.
    const before=fs.readFileSync(journal), start=performance.now();
    const result=await api("journal_sqlite_rehearsal",{confirmed:true});
    const ms=Math.round(performance.now()-start);
    assert.equal(result.entries,30000);
    assert.equal(result.bytes,before.length);
    assert.equal(result.mode,"wal");
    assert.ok(result.rollback && result.backup && result.identical);
    assert.deepEqual(fs.readFileSync(journal),before);
    console.log(JSON.stringify({entries:result.entries,verified_bytes:result.bytes,elapsed_ms:ms,mode:result.mode,unchanged:true}));
  } finally { await close(); fs.rmSync(temp,{recursive:true,force:true}); }
})().catch(err=>{console.error(err);process.exitCode=1;});
