# errchkjson v0.5.0 testdata (vendored)

Copied verbatim from `github.com/breml/errchkjson@v0.5.0/testdata/src/{standard,loop,nosafe,noexport,jsonv2nosafe}`
(MIT, see `LICENSE`). The golden cases `errchkjson`, `errchkjson-check-error-free` and
`errchkjson-report-no-exported{,-uniq}` and `errchkjson-jsonv2-nosafe` materialize them; the `// want` comments are upstream's
analysistest expectations and are not read by anything here. `jsonv2` and `jsonv2noexport` are left out until the
encoding/json/v2 struct checks (ledger errchkjson #3/#4) are ported: most of their calls pass structs.
