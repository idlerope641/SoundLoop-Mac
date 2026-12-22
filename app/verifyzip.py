import zipfile, os, shutil, subprocess, tempfile

z = 'Soundloop-mac-source.zip'
tmp = os.path.join(tempfile.gettempdir(), 'soundloop-ziptest')
shutil.rmtree(tmp, ignore_errors=True)
os.makedirs(tmp)
with zipfile.ZipFile(z) as f:
    f.extractall(tmp)
root = os.path.join(tmp, 'soundloop-mac-source')
print('extracted to', root)

for args in (
    ['cargo', 'check', '--bin', 'Soundloop'],
    ['cargo', 'check', '--bin', 'SoundloopSetup'],
    ['cargo', 'build', '--release', '--bin', 'Soundloop'],
):
    r = subprocess.run(args, cwd=root, capture_output=True, text=True)
    out = (r.stdout + r.stderr).strip().splitlines()
    warns = sum(1 for l in out if l.startswith('warning'))
    print(('OK  ' if r.returncode == 0 else 'FAIL'), ' '.join(args[1:4]),
          '| warnings:', warns, '|', out[-1][:70] if out else '')
    if r.returncode != 0:
        print('\n'.join(out[-12:]))
shutil.rmtree(tmp, ignore_errors=True)
