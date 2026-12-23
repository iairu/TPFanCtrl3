#!/usr/bin/env python3
"""Builds the program for Windows and its installer.

    packaging/build.py --bump            next patch version, then test and build the program (or: --bump minor, major)
    packaging/build.py                   test and build the program in its current version
    packaging/build.py msi               dist/TPFanCtrl3-<version>.zip with the installer, from the built program

The program is cross-compiled on Linux: rustup target i686-pc-windows-gnu, gcc-mingw-w64-i686. The WiX Toolset needs
Windows: dotnet tool install --global wix --version 5.0.2. The workflow does both on every push to develop and main,
and tries the installer out on Windows (packaging/installer/test.ps1).
"""
import os, subprocess, sys, zipfile

import version

os.chdir(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TARGET = "i686-pc-windows-gnu"  # 32-bit: TVicPort.dll only loads into 32-bit programs
EXE = f"target/{TARGET}/release/TPFanCtrl3.exe"


# Checks that do not fit, on purpose:
SUPPRESSED = [
    "ICE20",  # no wizard for administrative installations, and Windows' own box for files in use
    "ICE34",  # LAYOUT gets its default while running, to tell a choice on the command line from none
    "ICE38", "ICE43", "ICE57",  # the shortcuts are for all users
    "ICE61",  # a rebuild of the same version replaces the installed one
]


def run(*cmd):
    print("+", " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True)


def program():
    run("cargo", "test", "--quiet")
    run("cargo", "build", "--release", "--target", TARGET)
    print(EXE)


def msi():
    name = f"dist/TPFanCtrl3-{version.current()}"
    os.makedirs("dist", exist_ok=True)
    run("wix", "build", "-arch", "x86", "-pdbtype", "none", "-d", f"Version={version.current()}", "-d", f"Exe={EXE}",
        "-o", f"{name}.msi", "packaging/installer/Package.wxs", "packaging/installer/Wizard.wxs")
    run("wix", "msi", "validate", *(a for i in SUPPRESSED for a in ("-sice", i)), f"{name}.msi")
    with zipfile.ZipFile(f"{name}.zip", "w", zipfile.ZIP_DEFLATED) as z:
        z.write(f"{name}.msi", os.path.basename(f"{name}.msi"))
    print(f"{name}.zip")


if __name__ == "__main__":
    if sys.argv[1:] == ["msi"]:
        msi()
    else:
        if sys.argv[1:2] == ["--bump"]:
            version.bump(*sys.argv[2:3])
        program()
