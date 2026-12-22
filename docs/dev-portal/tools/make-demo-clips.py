#!/usr/bin/env python3
"""Optional media-authoring helper. The regular site build does not use this script.
Needs Pillow and FFmpeg with libvpx-vp9. Only curated demonstration PNGs are read.
"""
from pathlib import Path
from PIL import Image,ImageOps
import subprocess,tempfile
base=Path(__file__).resolve().parents[2]
dest=base/'dev-portal/assets/media'
shots=base/'screenshots'
collections={'task-creation':['tasks','generator','task-photo'],'work-intake':['works','docview','check'],'model-diagnostics':['model','passport','mcplog']}
W,H=1200,844
for name,fs in collections.items():
 with tempfile.TemporaryDirectory() as td:
  frames=[]
  for i,s in enumerate(fs):
   im=Image.open(shots/(s+'.png')).convert('RGB')
   im=ImageOps.contain(im,(W,H),Image.Resampling.LANCZOS)
   canvas=Image.new('RGB',(W,H),'#e1e6f4')
   canvas.paste(im,((W-im.width)//2,(H-im.height)//2))
   frames.append(canvas);canvas.save(Path(td)/f'{i:02}.png')
  frames[0].save(dest/(name+'-poster.webp'),quality=94,method=6)
  pal=[im.quantize(colors=256,method=Image.Quantize.MEDIANCUT,dither=Image.Dither.FLOYDSTEINBERG) for im in frames]
  pal[0].save(dest/(name+'.gif'),save_all=True,append_images=pal[1:],duration=[3000]*3,loop=0,optimize=True,disposal=2)
  subprocess.run(['ffmpeg','-hide_banner','-loglevel','error','-y','-framerate','1/3','-i',td+'/%02d.png','-t','9','-vf','fps=10,format=yuv420p','-c:v','libvpx-vp9','-crf','19','-b:v','0','-an',str(dest/(name+'.webm'))],check=True)
  for ext in ('.gif','.webm','-poster.webp'): print(name+ext,(dest/(name+ext)).stat().st_size)
