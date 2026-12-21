"""Create Windows x64 distribution files from a trusted package-windows.py ZIP."""
import argparse
import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import uuid
import xml.etree.ElementTree as ET
import zipfile

HERE = Path(__file__).resolve().parent
UPGRADE = uuid.UUID('3e943e7b-41af-48ac-b70c-075321382865')


def manifest(root, version):
    # Keep component IDs stable across upgrades, with one key file per component.
    wix = ET.Element('Wix', xmlns='http://schemas.microsoft.com/wix/2006/wi')
    child = ET.SubElement
    product = child(wix, 'Product', Id=str(uuid.uuid5(UPGRADE, version)).upper(),
                    UpgradeCode=str(UPGRADE).upper(), Name='ZENTOP',
                    Version=version, Manufacturer='t0or1', Language='1033')
    child(product, 'Package', InstallerVersion='500', Compressed='yes',
          InstallScope='perMachine')
    child(product, 'MajorUpgrade', DowngradeErrorMessage='A newer ZENTOP version is installed.')
    child(product, 'Media', Id='1', Cabinet='zentop.cab', EmbedCab='yes')
    child(product, 'Icon', Id='zentop.ico', SourceFile='zentop.ico')
    child(product, 'Property', Id='ARPPRODUCTICON', Value='zentop.ico')
    top = child(product, 'Directory', Id='TARGETDIR', Name='SourceDir')
    child(top, 'Directory', Id='ProgramMenuFolder')
    program = child(top, 'Directory', Id='ProgramFiles64Folder')
    app = child(program, 'Directory', Id='INSTALLDIR', Name='ZENTOP')
    feature = child(product, 'Feature', Id='Main', Title='ZENTOP', Level='1')
    dirs = {root: app}
    for path in sorted(root.rglob('*')):
        rel = path.relative_to(root).as_posix()
        uid = uuid.uuid5(UPGRADE, rel)
        parent = dirs[path.parent]
        if path.is_dir():
            dirs[path] = child(parent, 'Directory', Id='D'+uid.hex, Name=path.name)
            continue
        cid = 'C'+uid.hex
        component = child(parent, 'Component', Id=cid, Guid=str(uid).upper(), Win64='yes')
        file = child(component, 'File', Id='F'+uid.hex, Name=path.name,
                     Source='ZENTOP/'+rel, KeyPath='yes', DiskId='1')
        if rel == 'zentop.exe':
            child(file, 'Shortcut', Id='StartMenu', Directory='ProgramMenuFolder',
                  Name='ZENTOP', WorkingDirectory='INSTALLDIR', Icon='zentop.ico',
                  Advertise='yes')
        child(feature, 'ComponentRef', Id=cid)
    ET.ElementTree(wix).write(root.parent/'zentop.wxs', encoding='utf-8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('archive', type=Path)
    args = parser.parse_args()
    out = args.archive.resolve().parent
    version = tomllib.loads((HERE.parent/'Cargo.toml').read_text())['package']['version']
    with tempfile.TemporaryDirectory(dir=out) as work:
        tmp = Path(work)
        with zipfile.ZipFile(args.archive) as z:
            z.extractall(tmp)
        root = tmp/'ZENTOP'
        if not (root/'zentop.exe').is_file():
            parser.error('Expected ZENTOP/zentop.exe in the ZIP')
        shutil.copyfile(HERE/'zentop.ico', tmp/'zentop.ico')
        manifest(root, version)
        msi = 'ZENTOP-Setup-x64.msi'
        exe = 'ZENTOP-Portable-x64.exe'
        subprocess.run(['wixl', '-a', 'x64', '-o', msi, 'zentop.wxs'], cwd=tmp, check=True)
        subprocess.run(['makensis', '-V2', '-NOCD', '-DVERSION='+version,
                        HERE/'portable.nsi'], cwd=tmp, check=True)
        for name in (exe, msi):
            with (tmp/name).open('rb') as f:
                digest = hashlib.file_digest(f, 'sha256').hexdigest()
            (tmp/name).replace(out/name)
            (out/(name+'.sha256')).write_text(f'{digest}  {name}\n')
            print(digest, name)


if __name__ == '__main__':
    main()
