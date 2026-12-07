## Summary

<!-- What problem does this change solve, and what does it change? -->

## Type of change

- [ ] Bug fix
- [ ] golangci-lint parity fix
- [ ] New analyzer or linter behavior
- [ ] CLI or configuration change
- [ ] Performance improvement
- [ ] Documentation
- [ ] Tests, benchmarks, or release tooling
- [ ] Other

## Compatibility impact

<!-- Note any changes to findings, positions, messages, settings, output formats, exit codes, or performance. Write "None" when not applicable. -->

## Tests

<!-- List the commands you ran and their results. -->

- [ ] `cargo build --release -p guff-lint`
- [ ] `cargo test -p <crate-name>` for affected crates
- [ ] `./compat/run.sh --isolate --linter <name>` for each touched linter
- [ ] `./compat/run.sh --isolate` for analyzer, diagnostic, settings, or harness changes
- [ ] Documentation links and examples checked

## Checklist

- [ ] The change is focused and follows existing patterns.
- [ ] Tests cover the new or changed behavior.
- [ ] User-visible documentation is updated when needed.
- [ ] No compatibility allowlist entry was added to hide a fixable guff bug.
- [ ] No secrets or private code are included.
