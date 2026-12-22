import zipfile, os, shutil, subprocess, sys

z = 'Soundloop-mac-source.zip'
tmp = os.path.join(os.environ['TEMP'], 'soundloop-ziptest')
shutil.rmtree(tmp, ignore_errors=True)
os.makedirs(tmp)
with zipfile.ZipFile(z) as f:
    f.extractall(tmp)
root = os.path.join(tmp, 'soundloop-mac-source')
print('extracted to', root)

for args in (
    ['cargo', 'check', '--bin', 'Soundloop'],
    ['cargo', 'check', '--bin', 'SoundloopSetup'],
    ['cargo', 'check', '--target', 'aarch64-apple-darwin', '--bin', 'Soundloop'],
    ['cargo', 'check', '--target', 'aarch64-apple-darwin', '--bin', 'SoundloopSetup'],
):
    r = subprocess.run(args, cwd=root, capture_output=True, text=True)
    last = [l for l in (r.stdout + r.stderr).strip().splitlines() if l.strip()][-1:]
    print(('OK  ' if r.returncode == 0 else 'FAIL'), ' '.join(args[:3]), '|', last[0] if last else '')
shutil.rmtree(tmp, ignore_errors=True)
