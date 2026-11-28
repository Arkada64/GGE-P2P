"""Dump complete export lists and per-DLL import lists to text for grepping."""
import sys, os
sys.path.insert(0, os.path.dirname(__file__))
from pe_inspect import PE

def undecorate(sym):
    # Very rough: keep readable tokens from an MSVC decorated name.
    import re
    toks = re.findall(r'\?([A-Za-z_~][A-Za-z0-9_~]*)@', sym)
    if toks:
        return toks[0]
    return sym

def main():
    path, outdir = sys.argv[1], sys.argv[2]
    os.makedirs(outdir, exist_ok=True)
    p = PE(open(path, 'rb').read())
    base = os.path.splitext(os.path.basename(path))[0]
    ex = p.exports()
    with open(os.path.join(outdir, base + '.exports.txt'), 'w', encoding='utf-8') as f:
        for e in ex:
            f.write(e + '\n')
    with open(os.path.join(outdir, base + '.imports.txt'), 'w', encoding='utf-8') as f:
        for dll, funcs in p.imports():
            f.write('### %s (%d)\n' % (dll, len(funcs)))
            for fn in funcs:
                f.write(fn + '\n')
    print('%s: %d exports' % (base, len(ex)))
    for dll, funcs in p.imports():
        print('  import %-22s %d' % (dll, len(funcs)))

if __name__ == '__main__':
    main()
