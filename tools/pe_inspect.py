"""Minimal PE inspector: imports, exports, sections, and printable-string extraction.
No third-party deps. Usage: python pe_inspect.py <file> [--strings N] [--grep PATTERN]
"""
import sys, struct, re, os

def u16(b, o): return struct.unpack_from('<H', b, o)[0]
def u32(b, o): return struct.unpack_from('<I', b, o)[0]
def u64(b, o): return struct.unpack_from('<Q', b, o)[0]

class PE:
    def __init__(self, data):
        self.d = data
        if data[:2] != b'MZ': raise ValueError('not MZ')
        pe = u32(data, 0x3C)
        if data[pe:pe+4] != b'PE\0\0': raise ValueError('not PE')
        coff = pe + 4
        self.machine = u16(data, coff)
        self.nsec = u16(data, coff + 2)
        optsz = u16(data, coff + 16)
        self.opt = coff + 20
        magic = u16(data, self.opt)
        self.plus = (magic == 0x20b)
        self.imagebase = u64(data, self.opt+24) if self.plus else u32(data, self.opt+28)
        # data directories
        dd = self.opt + (112 if self.plus else 96)
        self.dirs = [(u32(data, dd+i*8), u32(data, dd+i*8+4)) for i in range(16)]
        self.secs = []
        so = self.opt + optsz
        for i in range(self.nsec):
            o = so + i*40
            name = data[o:o+8].rstrip(b'\0').decode('latin1')
            vsize, vaddr, rsize, raddr = u32(data,o+8), u32(data,o+12), u32(data,o+16), u32(data,o+20)
            self.secs.append((name, vaddr, vsize, raddr, rsize))

    def rva2off(self, rva):
        for name, vaddr, vsize, raddr, rsize in self.secs:
            if vaddr <= rva < vaddr + max(vsize, rsize):
                return raddr + (rva - vaddr)
        return None

    def cstr(self, rva):
        o = self.rva2off(rva)
        if o is None: return ''
        e = self.d.find(b'\0', o)
        return self.d[o:e].decode('latin1', 'replace')

    def imports(self):
        out = []
        if not self.dirs[1][0]: return out
        off = self.rva2off(self.dirs[1][0])
        while True:
            ilt, ts, fc, nameRVA, iat = (u32(self.d, off+i*4) for i in range(5))
            if not nameRVA: break
            dll = self.cstr(nameRVA)
            funcs = []
            t = self.rva2off(ilt or iat)
            while t is not None:
                ent = u64(self.d, t) if self.plus else u32(self.d, t)
                if not ent: break
                if ent & (1 << 63 if self.plus else 1 << 31):
                    funcs.append('#%d' % (ent & 0xFFFF))
                else:
                    funcs.append(self.cstr((ent & 0x7FFFFFFF) + 2))
                t += 8 if self.plus else 4
            out.append((dll, funcs))
            off += 20
        return out

    def exports(self):
        out = []
        if not self.dirs[0][0]: return out
        off = self.rva2off(self.dirs[0][0])
        nnames = u32(self.d, off+24)
        namesRVA = u32(self.d, off+32)
        o = self.rva2off(namesRVA)
        for i in range(nnames):
            out.append(self.cstr(u32(self.d, o+i*4)))
        return out

def strings(data, minlen=5):
    return [m.group().decode('latin1') for m in re.finditer(rb'[\x20-\x7e]{%d,}' % minlen, data)]

def main():
    path = sys.argv[1]
    data = open(path, 'rb').read()
    p = PE(data)
    print('=== %s  (%d bytes) ===' % (path, len(data)))
    print('machine=%04x sections=%s' % (p.machine, [s[0] for s in p.secs]))
    print('\n--- IMPORTS ---')
    for dll, funcs in p.imports():
        print('%-22s %d funcs' % (dll, len(funcs)))
    print('\n--- EXPORTS ---')
    ex = p.exports()
    print(', '.join(ex[:120]) if ex else '(none)')
    print('\n--- STRINGS ---')
    pat = None
    if '--grep' in sys.argv:
        pat = re.compile(sys.argv[sys.argv.index('--grep')+1], re.I)
    maxn = 400
    if '--strings' in sys.argv:
        maxn = int(sys.argv[sys.argv.index('--strings')+1])
    ss = strings(data)
    if pat:
        ss = [s for s in ss if pat.search(s)]
    for s in ss[:maxn]:
        print(s)

if __name__ == '__main__':
    main()
