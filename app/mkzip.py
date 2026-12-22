import os, zipfile, hashlib

src = 'transfer'
out = 'Soundloop-mac-source.zip'
skip_dirs = {'target', 'shots'}
skip_ext = {'.exe', '.msi', '.pdb', '.dll', '.new'}
added = 0

with zipfile.ZipFile(out, 'w', zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for root, dirs, files in os.walk(src):
        dirs[:] = sorted(d for d in dirs if d not in skip_dirs)
        for f in sorted(files):
            if os.path.splitext(f)[1].lower() in skip_ext:
                continue
            full = os.path.join(root, f)
            rel = os.path.relpath(full, src).replace('\\', '/')
            z.write(full, 'soundloop-mac-source/' + rel)
            added += 1

raw = open(out, 'rb').read()
print('files:', added)
print('bytes:', len(raw))
print('sha256:', hashlib.sha256(raw).hexdigest())
print('---')
for n in sorted(zipfile.ZipFile(out).namelist()):
    print(n)
