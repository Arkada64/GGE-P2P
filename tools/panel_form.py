"""Drive the panel's form without losing any current value.

Usage: python tools/panel_form.py go|stop [port]
Reads the page, replays every input/select exactly as rendered, then adds `then`.
"""
import html as H
import re
import sys
import time
import urllib.parse
import urllib.request

mode = sys.argv[1] if len(sys.argv) > 1 else "go"
port = sys.argv[2] if len(sys.argv) > 2 else "8099"
BASE = f"http://127.0.0.1:{port}/"

for _ in range(40):
    try:
        page = urllib.request.urlopen(BASE, timeout=2).read().decode()
        break
    except Exception:
        time.sleep(0.5)
else:
    print("panel never answered")
    sys.exit(1)

fields = []
for m in re.finditer(r"<input([^>]*)>", page):
    attrs = m.group(1)
    nm = re.search(r'name="([^"]*)"', attrs)
    if not nm:
        continue
    ty = re.search(r'type="([^"]*)"', attrs)
    ty = ty.group(1) if ty else "text"
    val = re.search(r'value="([^"]*)"', attrs)
    val = H.unescape(val.group(1)) if val else ""
    if ty == "checkbox":
        if "checked" in attrs:
            fields.append((nm.group(1), val or "1"))
    else:
        fields.append((nm.group(1), val))
for m in re.finditer(r'<select name="([^"]*)">(.*?)</select>', page, re.S):
    sel = re.search(r'<option value="([^"]*)" selected', m.group(2))
    if sel:
        fields.append((m.group(1), H.unescape(sel.group(1))))

data = urllib.parse.urlencode(fields + [("then", mode)]).encode()
req = urllib.request.Request(BASE, data=data, method="POST")
t0 = time.time()
out = urllib.request.urlopen(req, timeout=120).read().decode()
print(f"posted then={mode} in {time.time() - t0:.1f}s, {len(fields)} fields preserved")

note = re.search(r'<div class="note">(.*?)</div>', out, re.S)
print("NOTE:", H.unescape(note.group(1)).strip() if note else "(none)")
addr = re.findall(r'<p class="addr"><code>([^<]*)</code>', out)
print("ADDRESS:", addr[0] if addr else "none")
