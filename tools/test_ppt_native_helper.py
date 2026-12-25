"""Portable contract test with dummy Office objects. Never starts or contacts Office.

python tools/test_ppt_native_helper.py [path-to-pwsh-or-powershell]
"""
import base64
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import zipfile

MOCK = r"""
$dummySlide = [pscustomobject]@{}
$dummySlide | Add-Member ScriptMethod Export {
    param($path, $kind, $width, $height)
    if ($kind -cne 'PNG' -or $width -ne 1920 -or $height -ne 1080) { throw 'Incorrect export request' }
    [IO.File]::WriteAllBytes($path, [byte[]](85,73))
    if ($env:CASE -eq 'changed-during-export') { $dummyDeck.Saved = 0 }
}
$dummySlides = [pscustomobject]@{Count=4}
$dummySlides | Add-Member ScriptMethod Item {
    param($index)
    if ($index -ne 2) { throw 'Incorrect slide' }
    return $dummySlide
}
$dummyDeck = [pscustomobject]@{
  FullName=$env:PV_PPT_SOURCE; Saved=-1; Permission=[pscustomobject]@{Enabled=$false};
  IsFullyDownloaded=$true; Slides=$dummySlides; PageSetup=[pscustomobject]@{SlideWidth=960;SlideHeight=540}
}
$dummyApp=[pscustomobject]@{ActivePresentation=$dummyDeck;ActiveProtectedViewWindow=$null}
switch ($env:CASE) {
  'missing'       { $dummyApp=$null }
  'not-active'    { $dummyApp.ActivePresentation=$null }
  'another-file'  { $dummyDeck.FullName+='x' }
  'unsaved'       { $dummyDeck.Saved=0 }
  'protected'     { $dummyApp.ActiveProtectedViewWindow=[pscustomobject]@{} }
  'rights-managed'{ $dummyDeck.Permission.Enabled=$true }
  'cloud'         { $dummyDeck.IsFullyDownloaded=$false }
  'count'         { $dummySlides.Count=5 }
}
"""

def main():
    shell = sys.argv[1] if len(sys.argv)>1 else shutil.which("pwsh") or shutil.which("powershell")
    if not shell:
        sys.exit("Specify pwsh or Windows PowerShell")
    source = (Path(__file__).resolve().parents[1] / "src-tauri/src/engine/ppt_native.ps1").read_text()
    factory = "[Runtime.InteropServices.Marshal]::GetActiveObject('PowerPoint.Application')"
    assert source.count(factory)==1
    # The only acquisition of a COM object is replaced before any execution.
    script = MOCK + source.replace(factory, "$dummyApp")
    assert "::GetActiveObject(" not in script
    with tempfile.TemporaryDirectory() as d:
        deck = Path(d) / "ПР [sample] O'Brien.pptx"
        cases = {"ok":0,"missing":21,"not-active":23,"another-file":23,"unsaved":24,
                 "protected":22,"rights-managed":22,"cloud":26,"count":25,"stale":25,
                 "external":27,"active-object":27,"changed-during-export":24}
        tmp = Path(d) / "slide.png"
        for case, code in cases.items():
            tmp.unlink(missing_ok=True)
            with zipfile.ZipFile(deck, "w") as z:
                z.writestr("[Content_Types].xml",'<Types><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>')
                z.writestr("ppt/presentation.xml","<presentation/>")
                if case=="active-object": z.writestr("ppt/activeX/control.bin", b"fixture")
                if case=="external":
                    z.writestr("ppt/_rels/presentation.xml.rels", '<Relationships><Relationship TargetMode="Ext&#101;rnal" Target="https://invalid.example/"/></Relationships>')
            before=deck.read_bytes()
            env=dict(os.environ,CASE=case,PV_PPT_SOURCE=str(deck),PV_PPT_COUNT="4",PV_PPT_SLIDE="2",
                     PV_PPT_HASH=hashlib.sha256(before).hexdigest() if case!="stale" else "0"*64,PV_PPT_OUT=str(tmp))
            cmd=[shell,"-NoLogo","-NoProfile","-NonInteractive","-EncodedCommand",base64.b64encode(script.encode("utf-16le")).decode("ascii")]
            p=subprocess.run(cmd,env=env,capture_output=True,timeout=20)
            assert p.returncode==code,(case,p.returncode,code,p.stderr[:300])
            assert before==deck.read_bytes(),case
            assert tmp.exists()==(case in ("ok","changed-during-export")),case
            if tmp.exists(): assert tmp.read_bytes()==b"UI"
        print(f"{len(cases)} mocked PowerPoint-helper cases passed (no Office, no real documents)")
if __name__=="__main__":
    main()
