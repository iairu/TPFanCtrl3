"""Sorts and checks the tables inside a finished MSI. Needs olefile.

Windows Installer looks rows up by binary search, so every table must be stored in primary key order,
where text compares by its number in the string pool. msitools renumbers strings when it saves without
sorting the rows again. Wine does not mind; Windows then fails with internal error 2881.
"""
import struct
import olefile

ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz._"


def decode(name):
    out = ""
    for ch in name:
        c = ord(ch)
        if 0x3800 <= c < 0x4800:
            c -= 0x3800
            out += ALPHABET[c & 63] + ALPHABET[c >> 6]
        elif 0x4800 <= c < 0x4840:
            out += ALPHABET[c - 0x4800]
        else:
            out += "!" if c == 0x4840 else ch
    return out


class Msi:
    def __init__(self, path):
        self.path = path
        with olefile.OleFileIO(path) as f:
            self.entry = {decode(e[0]): e for e in f.listdir()}
            self.data = {n: f.openstream(e).read() for n, e in self.entry.items()}
        self._strings()
        # _Columns describes all other tables: table, number, name, type.
        self.schema = {}
        for t, num, name, kind in self._rows("_Columns", [self.ref, 2, self.ref, 2]):
            self.schema.setdefault(self.strings[t], []).append((num, self.strings[name], kind ^ 0x8000))
        self.schema = {t: [c[1:] for c in sorted(v)] for t, v in self.schema.items()}

    def _strings(self):
        pool, data = self.data["!_StringPool"], self.data["!_StringData"]
        self.ref = 3 if struct.unpack_from("<I", pool)[0] >> 31 else 2
        self.strings, self.refs, at, i = [""], [0], 0, 4
        while i < len(pool):
            n, refs = struct.unpack_from("<HH", pool, i)
            i += 4
            if n == 0 and refs:  # longer than 64 KiB: the count is the high word, the length follows
                low, count = struct.unpack_from("<HH", pool, i)
                n, refs = refs << 16 | low, count
                i += 4
            self.strings.append(data[at:at + n].decode("utf-8", "replace"))
            self.refs.append(refs)
            at += n

    def _rows(self, table, widths):
        d = self.data.get("!" + table, b"")
        n = len(d) // sum(widths)
        assert n * sum(widths) == len(d), f"{table}: damaged"
        columns, at = [], 0
        for w in widths:
            columns.append([int.from_bytes(d[at + i * w:at + i * w + w], "little") for i in range(n)])
            at += n * w
        return list(zip(*columns))

    def widths(self, table):
        return [self.ref if k & 0x800 else 4 if k & 0xFF == 4 else 2 for _, k in self.schema[table]]

    def keys(self, table):
        return [i for i, (_, k) in enumerate(self.schema[table]) if k & 0x2000]

    def raw(self, table):
        return self._rows(table, self.widths(table)) if table in self.schema else []

    def rows(self, table):
        text = [k & 0x800 for _, k in self.schema.get(table, [])]
        return [tuple(self.strings[v] if t else v & 0x7FFFFFFF if v > 0xFFFF else v ^ 0x8000 if v else None for v, t in zip(r, text)) for r in self.raw(table)]

    def sort(self):
        """Put all rows into key order. Sizes do not change, so the streams are rewritten in place."""
        changed = []
        with olefile.OleFileIO(self.path, write_mode=True) as f:
            for t in self.schema:
                rows, keys = self.raw(t), self.keys(t)
                order = sorted(rows, key=lambda r: [r[k] for k in keys])
                if order != rows:
                    new = b"".join(b"".join(v.to_bytes(w, "little") for v in col) for w, col in zip(self.widths(t), zip(*order)))
                    f.write_stream(self.entry["!" + t], new)
                    changed.append(t)
        return changed

    def problems(self):
        bad = []
        used = [0] * len(self.strings)
        for t in self.schema:
            rows, keys = self.raw(t), self.keys(t)
            k = [tuple(r[i] for i in keys) for r in rows]
            if k != sorted(k): bad.append(f"{t}: rows are not in key order")
            if len(set(k)) < len(k): bad.append(f"{t}: duplicate keys")
            for (name, kind), column in zip(self.schema[t], zip(*rows)):
                if not kind & 0x1000 and 0 in column: bad.append(f"{t}.{name}: empty value")
                if kind & 0x800:
                    for v in column:
                        if v >= len(used): bad.append(f"{t}.{name}: bad string {v}"); break
                        used[v] += 1
        bad += [f"string {self.strings[i]!r} is marked unused" for i, n in enumerate(used) if i and n and not self.refs[i]]
        return bad + self.ui_problems()

    def ui_problems(self):
        bad = []
        styles = {r[0] for r in self.rows("TextStyle")}
        dialogs = {r[0]: r for r in self.rows("Dialog")}
        images = {r[0] for r in self.rows("Binary")}
        controls = {d: {} for d in dialogs}
        for d, name, *c in self.rows("Control"):
            controls[d][name] = c
        for d, (_, _, _, w, h, _, _, *special) in dialogs.items():
            own = controls[d]
            bad += [f"{d}: no control {s}" for s in special if s and s not in own]
            follow = {n: c[8] for n, c in own.items() if c[8]}
            if follow:  # tab order must be one closed loop
                at, seen = next(iter(follow)), set()
                while at not in seen and at in follow:
                    seen.add(at)
                    at = follow[at]
                if seen != set(follow): bad.append(f"{d}: broken tab order")
            for n, (kind, cx, cy, cw, ch, _, _, text, *_) in own.items():
                if cx + cw > w or cy + ch > h: bad.append(f"{d}.{n}: outside the dialog")
                if kind == "Bitmap" and text not in images: bad.append(f"{d}.{n}: no image {text}")
                if text.startswith("{\\") and kind == "Text" and text[2:text.index("}")] not in styles: bad.append(f"{d}.{n}: no text style")
        for d, c, event, arg, *_ in self.rows("ControlEvent"):
            if c not in controls.get(d, {}): bad.append(f"event on missing control {d}.{c}")
            if event in ("NewDialog", "SpawnDialog") and arg not in dialogs: bad.append(f"{d}.{c}: no dialog {arg}")
        for t in ("ControlCondition", "EventMapping"):
            bad += [f"{t}: missing control {r[0]}.{r[1]}" for r in self.rows(t) if r[1] not in controls.get(r[0], {})]
        return bad


def finish(path):
    print("sorted:", ", ".join(Msi(path).sort()) or "nothing to do")
    bad = Msi(path).problems()
    if bad:
        raise SystemExit("The MSI is not valid:\n  " + "\n  ".join(bad))


if __name__ == "__main__":
    import sys
    print("\n".join(Msi(sys.argv[1]).problems()) or "ok")
