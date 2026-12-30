# The reject tier — configs golangci-lint refuses to start on

Every other tier under `compat/` compares two finding sets. This one exists for
the configs where upstream produces no finding set at all.

golangci-lint validates its configuration before it lints anything
(`config.Config.Validate`, plus per-linter settings validators such as
gocritic's `validateOptionsCombinations`), and a config that fails validation
ends the process with exit code 3. guff used to accept every one of these and
run — which is worse than either alternative, because it lints with an enable
set the user never asked for and nothing downstream can tell:

```yaml
linters:
  exclusions:
    rules:
      - linters: [errcheck]     # one condition: upstream will not start
```

golangci-lint calls that a config error. guff read it as "exclude every errcheck
finding" and printed a clean run.

## What a case is

```
cases/<name>/config.yml     the config (or config.toml / config.json)
cases/<name>/expected.txt   golangci-lint's reason, recorded by --regen
cases/<name>/accepts        marker: a control case both tools must run
```

Cases are pointed at `compat/reject/` itself — one package, one function, no
findings. Neither tool should get as far as reading it; a case that started
passing because the *code* changed would be a case that stopped testing the
config.

## What is compared

The **reason**, not the rendering. golangci-lint prints config errors as
`Error: <reason>` and per-linter settings errors through its logger as
`level=error msg="[linters_context] <reason>"`; guff prefixes its own name.
`reject.py` strips the frame from each and compares what is left, so these two
lines are a match:

```
Error: can't load config: invalid preset: stdErrorHandling
guff: can't load config: invalid preset: stdErrorHandling
```

One thing is rewritten before comparison, and only one: a refusal that ends by
telling the user how to list the linters can only name its own command
(`run 'golangci-lint help linters'` vs `run 'guff linters'`). That tail is
advice, not the reason, and guff printing golangci-lint's command at a user
would be a bug rather than compatibility, so both spellings collapse to one
token. Everything else is compared verbatim, which is the point of this tier.

A config that does not decode is reported with one `* …` line per value. All of
them are part of the reason.

Three things are asserted per case: golangci-lint **still** refuses it, guff
refuses it, and the reasons are equal. The first of those matters as much as the
others — a recorded expectation upstream has stopped producing is a case that
has quietly stopped testing anything.

Expected reasons are generated, never hand-written (`--regen`), the same rule
`compat/golden` follows: nobody types an expected value, so no assumption can
smuggle itself in.

## `_control`

A config that exercises the same keys *validly* — presets, an exclude rule with
two conditions, a severity default, `path-mode: abs` — and that both tools must
run. Without it, a tier whose job is to see failures could pass while failing
everything.

## Running

```sh
./compat/reject/run.sh                    # every case (CI gate)
./compat/reject/run.sh --case output-path-mode-rel
./compat/reject/run.sh --regen            # re-record golangci-lint's reasons
```

`reject.py`'s reason extraction is unit-tested in `compat/tests/test_reject.py`;
the rules themselves are asserted at the unit level in
`crates/guff-lint/tests/config_validate_test.rs`.

## Rules covered

| case | upstream |
|---|---|
| `exclude-rule-one-condition` | `BaseRule.Validate(2)` |
| `exclude-rule-path-and-path-except` | `BaseRule.Validate` |
| `exclude-rule-path-regex`, `exclude-rule-text-regex` | `BaseRule.Validate`: every pattern has to compile as a Go regexp |
| `severity-rule-source-regex` | same, for `severity.rules`; the pattern is one Rust's `regex` accepts |
| `exclusion-paths-regex` | `processors.NewExclusionPaths`, once the packages are loaded |
| `formatter-exclusion-path-regex`, `formatter-exclusion-path-empty` | `Loader.handleFormatterExclusions`: each `formatters.exclusions.paths` is an exclude rule |
| `exclusion-preset-camel-case` | `LinterExclusions.Validate` (kebab-case vocabulary only) |
| `severity-rules-without-default` | `Severity.Validate` |
| `severity-default-v1-spelling` | same rule; `default-severity` is v1's key and sets nothing in v2 |
| `output-path-mode-rel` | `Output.validatePathMode` (only `""` and `abs` exist) |
| `formatter-under-linters` | `Linters.validateNoFormatters` |
| `linter-under-formatters` | `Formatters.Validate` |
| `gocritic-enable-all-and-enabled-tags` | `gocritic.validateOptionsCombinations` |
| `gocritic-disable-all-and-disabled-checks` | same |
| `gocritic-disable-all-enabling-nothing` | same |
| `unknown-linter` | `Linters.Validate` — a name that is not a linter stops the run |
| `unknown-linter-under-disable` | `Validator.validateLintersNames` — `disable` is checked as written too |
| `unknown-linters-both-lists` | same; every unknown name, `enable` first, joined `'a,b,c'` |
| `unknown-linter-alias` | same; v1 aliases (`vet`, `gas`) are not v2 names |
| `unknown-linter-all` | same; `all` is a value of `default`, not a linter |
| `run-go-malformed`, `run-go-blank` | `goutil.CheckGoVersion`: `run.go` has to be a version (`go1.22` is not, `go1.22.3` is) |
| `run-go-too-new`, `run-go-too-new-prerelease` | same; it may not be newer than the Go golangci-lint was built with |
| `run-go-before-base-path`, `run-go-before-unknown-linter`, `run-go-after-typecheck` | where `Loader.Load` makes that check |
| `revive-unknown-rule`, `revive-argument-{type,option,regex,json}` | `reviveConfig.GetLintingRules`: the rule has to exist and take its arguments (a JSON number is a `float64`) |
| `revive-argument-null` | `getConfig` writes the settings as TOML, which has no null |
| `revive-exclude-glob` | `RuleConfig.Initialize` |
| `goconst-exclude-type-unknown` | goconst's `toType`: the analyzer fails, and with it the run |
| `gosmopolitan-script-unknown` | `validateUnicodeScriptName`: a key of Go's `unicode.Scripts`, spelled exactly |
| `run-go-patch-of-build`, `run-go-v-prefix` | accepted (control cases) |

guff matches with Rust's `regex`, but the check is a port of Go's
`regexp/syntax` parser, so the same patterns are refused. A pattern only Rust
refuses (`\Q…\E`, `a{,2}`, `[[]`) is not a config error: guff warns and goes on
without it, which is a known difference.

Both tools exit **3** on all of these (`exitcodes.Failure`; guff matched it in
#124), except the `revive-*` ones: revive alone is left out of the run, which
exits 7 when nothing else is reported (`exitcodes.ErrorWasLogged`). The tier itself asserts "both refuse", not the number — the exit code is
asserted in `crates/guff-lint/tests/cli_test.rs`.
