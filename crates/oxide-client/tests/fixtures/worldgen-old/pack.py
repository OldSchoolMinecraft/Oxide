import struct,gzip,sys
# name version seed x0 z0 n
def fnv(b,h=0xcbf29ce484222325):
    for x in b: h=((h^x)*0x100000001b3)&0xffffffffffffffff
    return h
def settled(i,m):
    if 8<=i<=11 or i in (30,31) or 37<=i<=40: return (0,0)
    if i==2: return (3,0)
    if i==18: return (18,m&7)
    if i==54: return (54,0)
    return (i,m)
out=[]
for l in open('worlds.txt'):
    if not l.strip(): continue
    name,ver,seed,x0,z0,n=l.split()
    out.append(f'world {ver} {name} {seed} {x0} {z0} {n}')
    d=open(f'run/{name}.bin','rb').read();a=0
    while a<len(d):
        cx,cz=struct.unpack('>ii',d[a:a+8]);b=d[a+8:a+8+32768];m=d[a+8+32768:a+8+65536];a+=8+65536
        k=struct.unpack('>i',d[a:a+4])[0];t=d[a+4:a+4+k].decode();a+=4+k
        out.append(f'chunk {cx} {cz} {fnv(bytes(v for p in zip(b,m) for v in p)):016x} {fnv(bytes(v for p in zip(b,m) for v in settled(*p))):016x}')
        out+=['tile '+s for s in t.splitlines() if s.startswith(('TileEntityChest','TileEntityMob'))]
F='X:/Oxide/.claude/worktrees/wr-land/crates/oxide-client/tests/fixtures/worldgen-old/chunks.txt.gz'
import os;os.makedirs(os.path.dirname(F),exist_ok=True)
with open(F,'wb') as f:
    g=gzip.GzipFile(filename='',mode='wb',fileobj=f,mtime=0);g.write(('\n'.join(out)+'\n').encode());g.close()
print(len(out),os.path.getsize(F))
