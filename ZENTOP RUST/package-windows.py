"""Package the Rust GUI and the transitive GTK 3 runtime without running Windows code."""
import argparse
import hashlib
import re
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODULES = Path("lib/gdk-pixbuf-2.0/2.10.0/loaders")


def imports(binary, objdump):
    text = subprocess.check_output([objdump, "-p", binary], text=True, errors="replace")
    if "pei-x86-64" not in text:
        raise ValueError(f"Expected a 64-bit Windows PE file at {binary}")
    return {s.lower() for s in re.findall(r"DLL Name:\s+(\S+)", text)}


def package(dst, args):
    def copy(src, name=None):
        out = dst / (name or src.name)
        out.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, out)
        return out

    gtk = args.gtk.resolve()
    available = {p.name.lower(): p for p in (gtk / "bin").glob("*.dll")}
    exe = copy(args.exe, "zentop.exe")
    subprocess.run([args.strip, "--strip-unneeded", exe], check=True)
    queue = [exe, copy(gtk / "bin/gdk-pixbuf-query-loaders.exe")]
    for fmt in ("png", "svg", "ico", "bmp"):
        name = "pixbufloader_svg.dll" if fmt == "svg" else f"libpixbufloader-{fmt}.dll"
        queue.append(copy(gtk / MODULES / name, MODULES / name))
    system = set()
    copied = set()
    while queue:
        for dll in sorted(imports(queue.pop(), args.objdump)):
            if dll in copied:
                continue
            if dll in available:
                queue.append(copy(available[dll]))
                copied.add(dll)
            elif dll.startswith(("lib", "msys-", "cyg")):
                raise ValueError(f"Missing non-system DLL {dll}")
            elif not dll.startswith(("api-ms-", "ext-ms-")):
                system.add(dll)
    print(f"Bundled {len(copied)} runtime DLLs. OS imports: {' '.join(sorted(system))}")

    schemas = Path("share/glib-2.0/schemas")
    for source in (gtk / schemas).glob("org.gtk.Settings.*.gschema.xml"):
        copy(source, schemas / source.name)
    subprocess.run([args.schemas, "--strict", dst / schemas], check=True)
    for theme in ("Adwaita", "hicolor"):
        icons = Path("share/icons") / theme
        copy(gtk / icons / "index.theme", icons / "index.theme")
    for part in ("symbolic", "scalable"):
        icons = Path("share/icons/Adwaita") / part
        shutil.copytree(gtk / icons, dst / icons)
    shutil.copytree(gtk / "share/licenses", dst / "licenses")
    shutil.copytree(args.repo / "themes", dst / "themes")
    for name in ("Inter-Regular.otf", "Inter-SemiBold.otf", "Inter-Bold.otf",
                 "Inter-ExtraBold.otf", "OFL.txt"):
        copy(args.repo / "fonts" / name, Path("fonts") / name)
    copy(HERE / "fonts.conf")
    for name in ("DejaVuSans.ttf", "DejaVu-COPYRIGHT.txt"):
        copy(HERE / "assets" / name, Path("fonts") / name)
    copy(args.repo / "LICENSE")
    copy(HERE / "WINDOWS.md", "LEEME.txt")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gtk", type=Path, required=True, help="MSYS2 UCRT64 prefix")
    parser.add_argument("--repo", type=Path, default=HERE.parent)
    parser.add_argument("--exe", type=Path, default=HERE / "target/x86_64-pc-windows-gnu/release/zentop.exe")
    parser.add_argument("--out", type=Path, default=HERE.parent / "dist/ZENTOP-Windows-x64.zip")
    parser.add_argument("--objdump", default="x86_64-w64-mingw32-objdump")
    parser.add_argument("--strip", default="x86_64-w64-mingw32-strip")
    parser.add_argument("--schemas", default="glib-compile-schemas")
    args = parser.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out.parent) as tmp:
        root = Path(tmp) / "ZENTOP"
        package(root, args)
        archive = Path(tmp) / "portable.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
            for f in sorted(root.rglob("*")):
                if f.is_file():
                    z.write(f, f.relative_to(root.parent))
        archive.replace(args.out)
    with args.out.open("rb") as f:
        print(hashlib.file_digest(f, "sha256").hexdigest(), args.out)


if __name__ == "__main__":
    main()
