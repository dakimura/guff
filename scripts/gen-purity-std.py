#!/usr/bin/env python3
"""Regenerate crates/guff-analysis/src/passes/facts/purity_std_{linux,darwin,windows}.txt.

The purity fact (honnef.co/go/tools analysis/facts/purity, `IsPure`) of every
standard-library function, as upstream computes it while analysing `std`.
Upstream infers purity from function bodies in every package it loads,
dependencies included, so `strings.ReplaceAll` is pure because its body only
calls `strings.Replace` (which is in `pureStdlib`) and `net/http.StatusText`
because it is a switch over constants. guff does not analyse the standard
library, so these tables stand in for the facts golangci-lint imports at each
call site.

Usage (needs network for `go mod download` the first time):

    PATH=<go1.27.1 toolchain>/bin:$PATH GOTOOLCHAIN=local \
        python3 scripts/gen-purity-std.py

Use the Go that CI uses (.go-version) and the staticcheck version that the
pinned golangci-lint pins (compat/pins.json). Raise the table when either of
those moves, not when the local Go does. Rows are `types.Func.FullName` with
the package *path* (`(*net/http.Request).WithContext`). Functions and methods
with an unexported name, and packages under `internal/` or `vendor/`, are
dropped: code outside the standard library cannot call them statically.
Test files are not loaded (`-test=false`): golangci-lint loads dependencies
without them.
"""

import os
import re
import subprocess
import sys
import tempfile

STATICCHECK = "honnef.co/go/tools@v0.8.2"
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "crates/guff-analysis/src/passes/facts")

DRIVER = """package main

import (
\t"golang.org/x/tools/go/analysis/singlechecker"
\t"honnef.co/go/tools/analysis/facts/purity"
)

func main() { singlechecker.Main(purity.Analyzer) }
"""


def convert(text):
    out = set()
    for line in text.splitlines():
        m = re.match(r"(.*)/src/(.*)/[^/]+\.go:\d+:\d+: object func (.*) has fact is pure$", line)
        if not m:
            continue
        path, sig = m.group(2), m.group(3)
        segs = path.split("/")
        if "internal" in segs or "vendor" in segs or "testdata" in segs:
            continue
        if sig.startswith("("):
            depth = 0
            for i, c in enumerate(sig):
                if c == "(":
                    depth += 1
                elif c == ")":
                    depth -= 1
                    if depth == 0:
                        break
            recv, rest = sig[1:i], sig[i + 2 :]
            star = "*" if recv.startswith("*") else ""
            # The debug output qualifies by package *name*; use the path.
            typ = recv.lstrip("*").split(".", 1)[1]
            name = re.match(r"[^(\[]+", rest).group(0)
            key = f"({star}{path}.{typ}).{name}"
        else:
            name = re.match(r"[^(\[]+", sig).group(0).rsplit(".", 1)[-1]
            key = f"{path}.{name}"
        if not name[:1].isupper():
            continue
        out.add(key)
    return out


def main():
    goversion = subprocess.check_output(["go", "env", "GOVERSION"], text=True).strip()
    with tempfile.TemporaryDirectory() as tmp:
        with open(os.path.join(tmp, "go.mod"), "w") as f:
            f.write(f"module purfacts\n\ngo 1.27\n\nrequire {STATICCHECK.replace('@', ' ')}\n")
        os.mkdir(os.path.join(tmp, "cmd"))
        with open(os.path.join(tmp, "cmd", "main.go"), "w") as f:
            f.write(DRIVER)
        env = dict(os.environ, GOFLAGS="-mod=mod")
        subprocess.check_call(["go", "mod", "tidy"], cwd=tmp, env=env)
        exe = os.path.join(tmp, "pf")
        subprocess.check_call(["go", "build", "-o", exe, "./cmd"], cwd=tmp, env=env)
        def facts(goos, goarch, cgo):
            run = subprocess.run(
                [exe, "-debug=f", "-test=false", "std"],
                cwd=tmp,
                env=dict(os.environ, GOOS=goos, GOARCH=goarch, CGO_ENABLED=cgo),
                capture_output=True,
                text=True,
            )
            if run.returncode != 0:
                sys.exit(run.stderr[-2000:])
            rows = convert(run.stdout + run.stderr)
            if "strings.ReplaceAll" not in rows:
                sys.exit("no IsPure fact for strings.ReplaceAll: did the output format change?")
            return rows

        # golangci-lint on linux and darwin loads std with cgo on, but cgo
        # cannot cross-compile from here: linux is analysed with cgo off.
        # The rows a cgo-off build adds are stubs (`plugin.Open` from
        # plugin_stubs.go); measure them natively on darwin and drop them
        # from the cross-built linux table. windows has no such split.
        darwin = facts("darwin", "arm64", "1")
        cgo_stubs = facts("darwin", "arm64", "0") - darwin
        if len(cgo_stubs) > 5:
            sys.exit(f"unexpectedly many cgo-dependent rows: {sorted(cgo_stubs)}")
        tables = {
            "linux": ("amd64", facts("linux", "amd64", "0") - cgo_stubs),
            "darwin": ("arm64", darwin),
            "windows": ("amd64", facts("windows", "amd64", "0")),
        }
        for goos, (goarch, rows) in tables.items():
            dst = os.path.join(OUT, f"purity_std_{goos}.txt")
            with open(dst, "w") as f:
                f.write(f"# Generated by scripts/gen-purity-std.py from {STATICCHECK.replace('@', ' ')}\n")
                f.write(f"# analysis/facts/purity run over std with {goversion} GOOS={goos} GOARCH={goarch}. Do not edit.\n")
                for k in sorted(rows):
                    f.write(f"{k}\n")
            print(f"{dst}: {len(rows)} rows")
        print(f"cgo-dependent rows dropped from linux: {sorted(cgo_stubs)}")

if __name__ == "__main__":
    main()
