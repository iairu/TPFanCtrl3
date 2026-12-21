#!/usr/bin/env python3
"""The version in Cargo.toml.

    packaging/version.py            print it
    packaging/version.py release    make it newer than the last release, for the release workflow
    packaging/version.py 3.2.1      set it

Every release needs a higher version than the one before, or Windows does not upgrade in place. A version
that was already raised in the repository is used as it is; otherwise the last number of the last release goes up.
"""
import os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
parse = lambda s: [int(x) for x in s.split(".")]
text = lambda v: ".".join(map(str, v))


def current():
    return re.search(r'^version = "(\d+\.\d+\.\d+)"', open(f"{ROOT}/Cargo.toml").read(), re.M)[1]


def released():
    tags = subprocess.run(["git", "tag", "--list", "v*"], cwd=ROOT, check=True, capture_output=True, text=True).stdout.split()
    return max((parse(t[1:]) for t in tags if re.fullmatch(r"v\d+\.\d+\.\d+", t)), default=[0, 0, 0])


def write(v):
    for file, pattern in [("Cargo.toml", r'^(version = ")[^"]*'), ("Cargo.lock", r'^(name = "tpfanctrl3"\nversion = ")[^"]*')]:
        s = open(f"{ROOT}/{file}").read()
        open(f"{ROOT}/{file}", "w").write(re.sub(pattern, lambda m: m[1] + v, s, count=1, flags=re.M))


def bump(part="patch"):
    v = max(parse(current()), released())
    i = ["major", "minor", "patch"].index(part)
    write(text(v[:i] + [v[i] + 1] + [0] * (2 - i)))


if __name__ == "__main__":
    if sys.argv[1:] == ["release"] and parse(current()) <= released():
        bump()
    elif re.fullmatch(r"\d+\.\d+\.\d+", "".join(sys.argv[1:])):
        write(sys.argv[1])
    print(current())
