import assert from "node:assert/strict";
import {pptGeometry,pptTextBounds} from "../ui/modules/checking/ppt-geometry.mjs";
import {presetShapes} from "../ui/modules/checking/ppt-presets.mjs";

const names=Object.keys(presetShapes);
assert.equal(names.length,187);
for (const [w,h] of [[120,80],[28,160],[500,40]]) {
  for (const geom of names) {
    const paths=pptGeometry({geom},w,h);
    assert.ok(paths?.length,`${geom} ${w}×${h}`);
    for(const {d} of paths) {
      assert.match(d,/^[MLQCAZ0-9eE+ .-]+$/,`${geom}: нечисловая команда`);
      assert.ok(d.startsWith("M"),geom);
    }
  }
}

const d=(g)=>pptGeometry(g,120,80)[0].d;
assert.match(d({geom:"hexagon"}),/^M0 40L20 /);
assert.equal((d({geom:"hexagon"}).match(/L/g)||[]).length,5);
assert.match(d({geom:"hexagon",adjust:["adj val 40000"]}),/^M0 40L32 /);
assert.equal(d({geom:"line"}),"M0 0L120 80");
assert.match(d({geom:"ellipse"}),/^M0 40A60 40 .*Z$/);
const custom={customGeom:[[],["k */ w 1 4"],[[0,0,"norm",false,["M 0 0","Q k 0 w h","Z"]],[100,100,"none",true,["M 10 20","C 20 30 40 60 100 80"]]]],geomW:600000,geomH:300000};
const got=pptGeometry(custom,120,80);
assert.deepEqual(got,[{d:"M0 0Q30 0 120 80Z",fill:"norm",stroke:false},{d:"M12 16C24 24 48 48 120 64",fill:"none",stroke:true}]);
const fullCircle={customGeom:[[],[],[[100,100,"norm",true,["M 100 50","A 50 50 0 21600000","Z"]]]]};
assert.equal(d(fullCircle),"M120 40A60 40 0 0 1 0 40A60 40 0 0 1 120 40Z");
assert.equal(pptGeometry({geom:"несуществующая"},100,100),null);
assert.equal(pptGeometry({geom:"constructor"},100,100),null);
assert.equal(pptGeometry({customGeom:[[],[],[[1,1,"norm",true,["M ? 0"]]]]},100,100),null);

assert.deepEqual(pptTextBounds({geom:"rect"},120,80),{x:0,y:0,w:120,h:80});
assert.deepEqual(pptTextBounds({geom:"diamond"},120,80),{x:30,y:20,w:60,h:40});
assert.deepEqual(pptTextBounds({geom:"hexagon"},120,80),{x:16.66667,y:11.11111,w:86.66667,h:57.77778});
assert.deepEqual(pptTextBounds({geom:"hexagon",adjust:["adj val 40000"]},120,80),{x:21,y:14,w:78,h:52});
assert.deepEqual(pptTextBounds({geom:"rightArrow"},120,80),{x:0,y:20,w:100,h:40});
assert.deepEqual(pptTextBounds({geom:"rightArrow",adjust:["adj1 val 25000"]},120,80),{x:0,y:30,w:110,h:20});
assert.deepEqual(pptTextBounds({geom:"diamond",geomW:600000,geomH:300000},120,80),{x:30,y:20,w:60,h:40});
const customBounds={...custom,customGeom:[...custom.customGeom,["k","t","r","b"]]};
assert.deepEqual(pptTextBounds(customBounds,120,80),{x:30,y:0,w:90,h:80});
assert.equal(pptTextBounds(custom,120,80),null);
assert.equal(pptTextBounds({geom:"line"},120,80),null);
assert.equal(pptTextBounds({geom:"diamond"},0,80),null);
assert.equal(pptTextBounds({geom:"unknown"},120,80),null);
assert.equal(pptTextBounds({...custom,customGeom:[...custom.customGeom,["r","t","l","b"]]},120,80),null);
assert.equal(pptTextBounds({...custom,customGeom:[...custom.customGeom,["r\"><script>","t","l","b"]]},120,80),null);
let found=0;
for (const geom of names) {
  const b=pptTextBounds({geom},120,80);
  if(b) found++;
}
assert.equal(found,181); // 5 presets without a text rect; pie's source rectangle is invalid at defaults.
console.log("Геометрия PPTX: 187 пресетов × 3 пропорции, корректировки, эллиптические дуги, произвольные контуры и 181 текстовый прямоугольник — OK");
