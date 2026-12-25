"""Generate offline preset geometry. Usage: python tools/build_ppt_geometry_presets.py POI_CHECKOUT."""
import hashlib
import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

REV = "ae74620de8a828f4ec1466773bfb52202a3bc433"
SRC = "poi/src/main/resources/org/apache/poi/sl/draw/geom/presetShapeDefinitions.xml"
root = Path(sys.argv[1])
raw = (root / SRC).read_bytes()
if hashlib.sha256(raw).hexdigest() != "4a762444d8d85876881c02a5b1dedf6f73006fcd8acb7b4e393435615b37c780":
    raise ValueError(f"Expected Apache POI {REV} preset definitions")
shapes = ET.fromstring(raw)
for e in shapes.iter():
    e.tag = e.tag.split("}")[-1]
ops = {"moveTo":"M","lnTo":"L","arcTo":"A","quadBezTo":"Q","cubicBezTo":"C","close":"Z"}
rows = []
for s in shapes:
    guides = lambda group: [g.attrib["name"] + " " + g.attrib["fmla"].strip() for g in s.findall(group + "/gd")]
    paths = []
    for path in s.findall("pathLst/path"):
        cmds = []
        for cmd in path:
            args = [cmd.attrib[k] for k in ("wR","hR","stAng","swAng")] if cmd.tag == "arcTo" else [pt.attrib[k] for pt in cmd.findall("pt") for k in ("x","y")]
            cmds.append(" ".join([ops[cmd.tag], *args]))
        paths.append([int(path.get("w",0)),int(path.get("h",0)),path.get("fill","norm"),path.get("stroke","true")!="false",cmds])
    rect=s.find("rect")
    bounds=[rect.attrib[k] for k in ("l","t","r","b")] if rect is not None else None
    rows.append(json.dumps(s.tag) + ":" + json.dumps([guides("avLst"),guides("gdLst"),paths,bounds], separators=(",",":")))
header = (
    "/* Adapted (presets, guide formulas, text rectangles and contour commands; XML converted to compact data).\n"
    f"   Source: https://github.com/apache/poi/blob/{REV}/{SRC}\n"
    "   Regenerate with tools/build_ppt_geometry_presets.py using the pinned POI checkout.\n\n"
    + (root / "legal/NOTICE").read_text() + "\n" + (root / "legal/LICENSE").read_text() + "\n*/\n"
    '/** @type {Record<string, import("./ppt-geometry.mjs").GeometryDef>} */\nexport const presetShapes = {\n'
)
outfile = Path(__file__).resolve().parents[1] / "ui/modules/checking/ppt-presets.mjs"
outfile.write_text(header + ",\n".join(rows) + "\n};\n", encoding="utf-8")
