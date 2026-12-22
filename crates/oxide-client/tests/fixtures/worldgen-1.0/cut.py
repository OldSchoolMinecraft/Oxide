#!/usr/bin/env python3
"""Cuts the ports' Java golden files down to what the client's tests replay, and gzips them.
Nothing is recomputed: every value kept is Java's. Block dumps ("B x y z id meta", sorted by
x, z, y) are run-length packed along y as "b x y z id meta n"; the tests unpack them."""
import gzip, os, sys
P='/tmp/claude-1000/s/472490804188/scratchpad/port'
OUT='/media/moderator_man/SeagateLinux/CodeVault/Rust/Oxide/crates/oxide-client/tests/fixtures/worldgen-1.0'
os.makedirs(OUT, exist_ok=True)
def rd(p): return open(f'{P}/{p}').read().split('\n')
def pack(lines):
    out=[]; run=None
    def flush():
        nonlocal run
        if run: out.append('b %d %d %d %d %d %d'%tuple(run)); run=None
    for l in lines:
        if l.startswith('B '):
            x,y,z,i,m=map(int,l.split(' ')[1:])
            if run and run[0]==x and run[2]==z and run[3]==i and run[4]==m and run[1]+run[5]==y:
                run[5]+=1
            else:
                flush(); run=[x,y,z,i,m,1]
        else:
            flush(); out.append(l)
    flush()
    return out
def wr(name, lines):
    while lines and lines[-1]=='': lines.pop()
    data=('\n'.join(lines)+'\n').encode()
    path=f'{OUT}/{name}.gz'
    with open(path,'wb') as f:
        with gzip.GzipFile(fileobj=f, mode='wb', compresslevel=9, mtime=0, filename='') as g: g.write(data)
    print(f'{os.path.getsize(path):8d} {len(data):9d} {name}')

# --- biome layers: both scales, temperatures and rainfall, whole chunks, single points.
L=rd('biomes/golden/layers.txt'); keep=[]; i=0; points={}
SEEDS={'0','-4172144997902289642','9223372036854775807'}
while i<len(L) and L[i]:
    p=L[i].split(' ')
    if p[0]=='P':
        if p[1] in SEEDS and points.get(p[1],0)<120:
            points[p[1]]=points.get(p[1],0)+1; keep.append(L[i])
        i+=1; continue
    size=tuple(p[4:6]) if p[0] in 'BQTRtr' else None
    ok=p[1] in SEEDS and (size in (('16','16'),('21','10'),('10','10'),('1','1')) or p[0] in 'CD')
    if ok and p[0] in 'CD':
        ok = (p[2],p[3]) in (('0','0'),('-1','-1')) or p[1]=='0'
    if ok: keep+= [L[i],L[i+1]]
    i+=2
L=rd('biomes/golden/layers3.txt'); n=0; i=0
while i<len(L) and L[i] and n<6:
    if L[i][0] in 'BQ': keep+=[L[i],L[i+1]]; n+=1
    i+=2
wr('layers.txt', keep)
L=rd('biomes/golden/find.txt')
F=[l for l in L if l.startswith('F')][:40]; V=[l for l in L if l.startswith('V')][:400]
wr('find.txt', F+V)

# --- terrain: chunks given Java's biome arrays.
def chunks(file, want):
    L=rd('terrain/golden/'+file); out=[L[0]]; i=1
    while i<len(L) and L[i]:
        if L[i] in want: out+=L[i:i+7]
        i+=7
    return out
T=chunks('seed_173_h128_s63.txt', {'chunk 0 0','chunk 7 -13'})
L=rd('terrain/golden/seed_-4172144997902289642_h128_s63_rare.txt')
# the chunks of the rare file that hold ice (4f) and mycelium (6e) in their finished blocks
out=[L[0]]; i=1; got=set()
while i<len(L) and L[i]:
    b=L[i+6].split(' ')[1]; ids={b[k:k+2] for k in range(0,len(b),2)}
    for want in ('4f','6e','18'):
        if want in ids and want not in got: got.add(want); out+=L[i:i+7]; break
    i+=7
T+=out
T+=chunks('seed_0_h128_s63.txt', {'chunk -150 30'})
wr('terrain.txt', T)

# --- carvers: caves, ravines and both, in both synthetic inputs.
L=rd('carvers/golden/carvers.txt'); best={}
for l in L:
    if not l: continue
    p=l.split(' ',6); k=(p[3],p[4]); d=int(p[5])
    best.setdefault(k,[]).append((d,l))
keep=[]
for k,v in sorted(best.items()):
    v.sort(key=lambda t:-t[0])
    keep+=[l for _,l in v[:5]]+[l for _,l in v[200:203]]
wr('carvers.txt', keep)
L=rd('carvers/golden/minable.txt'); keep=[]; streams=0
for l in L:
    if not l: continue
    keep.append(l)
    if l.startswith('next'):
        streams+=1
        if streams==60: break
wr('minable.txt', keep)

# --- decorator features: the first seed's run of each.
for name in ('sand','clay','swamp'):
    L=rd(f'decorator/golden/gen_{name}.txt'); end=[k for k,l in enumerate(L) if l.startswith('SEED')][1]
    wr(f'gen_{name}.txt', pack(L[:end]))

# --- structures.
wr('mineshaft.txt', pack(rd('structures/golden/mineshaft_0_1c.txt')))
wr('village.txt', pack(rd('village/golden/village_0_2.txt')))
wr('fortress.txt', pack(rd('fortress/golden/fortress_3_0_1.txt')))
L=rd('stronghold/golden/sh_place.txt'); wr('stronghold_place.txt', L[:90])
# The first of a world's three strongholds: the dump up to the second, and the blocks, chests
# and spawners of the 22 by 22 chunks populated for the first (each populates +8..+23).
L=rd('stronghold/golden/sh_world_1_1.txt')
coords=[k for k,l in enumerate(L) if l.startswith('COORD')]
cx,cz=map(int,L[coords[0]].split(' ')[1:])
x0,z0=(cx-11)*16+8,(cz-11)*16+8
head=L[:coords[1]]
def inside(l):
    p=l.split(' ')
    return p[0] in ('B','C','S') and x0<=int(p[1])<x0+22*16 and z0<=int(p[3])<z0+22*16
tail=[l for l in L[coords[2]:] if inside(l)]
wr('stronghold.txt', pack(head+tail))
