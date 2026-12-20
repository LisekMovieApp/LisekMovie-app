"""Faza 44: Lucide icons (ISC, https://lucide.dev) as one SVG path each, the
format of LisekMovie-Frontend/src/lib/components/Icon.svelte.

    npm pack lucide-static && tar xzf lucide-static-*.tgz
    python3 tools/lucide_to_path.py package/icons puzzle=puzzle gamepad=gamepad-2

Prints `name: { d: '...' }` lines to paste into SHAPES. Circles, ellipses,
rects (also rounded), lines and polylines become path commands; the tiny
filled dots some icons have (r <= 1) are drawn by the stroke alone.
"""
import re, sys, xml.etree.ElementTree as ET
def f(v):
    v=float(v); return ('%g'%v)
def rect(a):
    x,y,w,h=(float(a.get(k,0)) for k in 'x y width height'.split())
    rx=float(a.get('rx',a.get('ry',0))); ry=float(a.get('ry',rx))
    if rx==0: return f"M{f(x)} {f(y)}h{f(w)}v{f(h)}h{f(-w)}z"
    return (f"M{f(x+rx)} {f(y)}h{f(w-2*rx)}a{f(rx)} {f(ry)} 0 0 1 {f(rx)} {f(ry)}v{f(h-2*ry)}"
            f"a{f(rx)} {f(ry)} 0 0 1 {f(-rx)} {f(ry)}h{f(-(w-2*rx))}a{f(rx)} {f(ry)} 0 0 1 {f(-rx)} {f(-ry)}"
            f"v{f(-(h-2*ry))}a{f(rx)} {f(ry)} 0 0 1 {f(rx)} {f(-ry)}z")
def ell(cx,cy,rx,ry):
    return f"M{f(cx-rx)} {f(cy)}a{f(rx)} {f(ry)} 0 1 0 {f(2*rx)} 0a{f(rx)} {f(ry)} 0 1 0 {f(-2*rx)} 0"
def conv(path):
    root=ET.parse(path).getroot(); out=[]
    for e in root:
        tag=e.tag.split('}')[1]; a=e.attrib
        if a.get('fill') not in (None,'none') and not (tag=='circle' and float(a['r'])<=1): raise SystemExit(f'filled element in {path}')
        if tag=='path':
            d=a['d'].strip()
            if d[0]=='m':
                # A leading relative move is absolute, but the pairs after it
                # stay relative line-tos: write them with an explicit `l`.
                m=re.match(r'm\s*(-?(?:\d+\.?\d*|\.\d+))[\s,]*(-?(?:\d+\.?\d*|\.\d+))\s*,?\s*', d)
                rest=d[m.end():]
                d=f'M{m.group(1)} {m.group(2)}'+(('l'+rest) if rest and not rest[0].isalpha() else rest)
            out.append(d)
        elif tag=='rect': out.append(rect(a))
        elif tag=='circle': out.append(ell(float(a['cx']),float(a['cy']),float(a['r']),float(a['r'])))
        elif tag=='ellipse': out.append(ell(float(a['cx']),float(a['cy']),float(a['rx']),float(a['ry'])))
        elif tag=='line': out.append(f"M{a['x1']} {a['y1']}L{a['x2']} {a['y2']}")
        elif tag in ('polyline','polygon'):
            p=a['points'].split(); out.append('M'+p[0]+''.join('L'+q for q in p[1:])+('z' if tag=='polygon' else ''))
        else: raise SystemExit(tag)
    return ''.join(out)
for spec in sys.argv[2:]:
    name,lucide=spec.split('=')
    print(f"\t\t{name}: {{ d: '{conv(sys.argv[1]+'/'+lucide+'.svg')}' }}, // lucide:{lucide}")
