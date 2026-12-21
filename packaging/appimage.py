#!/usr/bin/env python3
"""Builds dist/TPFanCtrl3-<version>-x86_64.AppImage for the version in Cargo.toml.

Runs on Linux with: mksquashfs (squashfs-tools), libxkbcommon-x11-0, libxcursor1, libxi6. The result needs at least
the C library of the system it is built on, so releases are built on an old one (see .github/workflows/release.yml).
"""
import hashlib, json, os, re, shutil, subprocess, sys, urllib.request

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
sys.path.insert(0, "packaging")
from version import current

NAME = "TPFanCtrl3"
# The small program at the start of every AppImage, which mounts the rest and starts it.
RUNTIME = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
RUNTIME_SHA256 = "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"
# Not on every desktop, so they come along; used only where the system has none (see bundled_libraries in src/linux/app.rs).
LIBRARIES = ["libX11-xcb.so.1", "libxcb-xkb.so.1", "libxkbcommon.so.0", "libxkbcommon-x11.so.0", "libXrender.so.1", "libXfixes.so.3", "libXcursor.so.1", "libXext.so.6", "libXi.so.6"]
DESKTOP = f"""[Desktop Entry]
Type=Application
Name={NAME}
GenericName=Fan control
Comment=Fan control for business laptops
Exec={NAME}
Icon=tpfanctrl3
Categories=System;Settings;HardwareSettings;
Keywords=fan;temperature;cooling;noise;
StartupWMClass=tpfanctrl3
Terminal=false
"""


def runtime():
    file = f"target/runtime-{RUNTIME_SHA256[:12]}"
    if not os.path.exists(file):
        data = urllib.request.urlopen(RUNTIME, timeout=60).read()
        got = hashlib.sha256(data).hexdigest()
        if got != RUNTIME_SHA256:
            sys.exit(f"The AppImage runtime has changed: {got}")
        open(file, "wb").write(data)
    return open(file, "rb").read()


def libraries():
    cache = subprocess.run(["/sbin/ldconfig", "-p"], check=True, capture_output=True, text=True).stdout
    for name in LIBRARIES:
        found = re.search(rf"^\s*{re.escape(name)} \(libc6,x86-64\) => (\S+)$", cache, re.M)
        if not found:
            sys.exit(f"{name} is not installed")
        yield name, found[1]


def licences():
    """The licence texts of everything inside, each once."""
    args = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-unknown-linux-gnu"]
    meta = json.loads(subprocess.run(args, check=True, capture_output=True, text=True).stdout)
    texts = {}
    for p in sorted(meta["packages"], key=lambda p: p["name"]):
        if p["source"]:
            folder = os.path.dirname(p["manifest_path"])
            files = [f for f in sorted(os.listdir(folder)) if re.match(r"(?i)licen[cs]e|copying|notice|copyright", f) and os.path.isfile(f"{folder}/{f}")]
            for f in files:
                texts.setdefault(open(f"{folder}/{f}", errors="replace").read().strip(), []).append(f"{p['name']} {p['version']}")
            if not files:
                texts.setdefault(f"License: {p['license']}. Source: {p['repository']}", []).append(f"{p['name']} {p['version']}")
    for name, path in libraries():
        package = subprocess.run(["dpkg", "-S", os.path.realpath(path)], capture_output=True, text=True).stdout or \
            subprocess.run(["dpkg", "-S", os.path.realpath(path).removeprefix("/usr")], capture_output=True, text=True).stdout
        texts.setdefault(open(f"/usr/share/doc/{package.split(':')[0]}/copyright").read().strip(), []).append(name)
    head = f"{NAME} is in the public domain (see LICENSE). It contains these separate works.\n" \
        "The AppImage starts with the type2-runtime (MIT), which includes libfuse (LGPL-2.1), squashfuse and others:\n" \
        "https://github.com/AppImage/type2-runtime\n"
    return head + "".join(f"\n{'=' * 80}\n{', '.join(names)}\n{'-' * 80}\n{text}\n" for text, names in texts.items())


def main():
    subprocess.run(["cargo", "build", "--release", "--locked"], check=True)
    app = "target/AppDir"
    shutil.rmtree(app, ignore_errors=True)
    os.makedirs(f"{app}/usr/bin")
    os.makedirs(f"{app}/usr/lib")
    shutil.copy(f"target/release/{NAME}", f"{app}/usr/bin/")
    os.symlink(f"usr/bin/{NAME}", f"{app}/AppRun")
    open(f"{app}/tpfanctrl3.desktop", "w").write(DESKTOP)
    shutil.copy("assets/icon.png", f"{app}/tpfanctrl3.png")
    os.symlink("tpfanctrl3.png", f"{app}/.DirIcon")
    for name, path in libraries():
        shutil.copy(os.path.realpath(path), f"{app}/usr/lib/{name}")
    docs = f"{app}/usr/share/doc/{NAME}"
    os.makedirs(docs)
    open(f"{docs}/THIRD-PARTY.txt", "w").write(licences())
    shutil.copy("LICENSE", docs)
    shutil.copy("assets/fonts/OFL.txt", docs)

    os.makedirs("dist", exist_ok=True)
    out = f"dist/{NAME}-{current()}-x86_64.AppImage"
    subprocess.run(["mksquashfs", app, "target/app.squashfs", "-root-owned", "-noappend", "-comp", "zstd", "-Xcompression-level", "19", "-quiet", "-no-progress"], check=True)
    with open(out, "wb") as f:
        f.write(runtime())
        f.write(open("target/app.squashfs", "rb").read())
    os.chmod(out, 0o755)
    print(out)


if __name__ == "__main__":
    main()
