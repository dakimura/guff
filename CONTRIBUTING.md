# Contributing to guff

Thanks for helping improve guff. Contributions are welcome for bug fixes,
golangci-lint parity work, documentation, tests, benchmarks, and release
tooling.

## Before you start

- Search existing issues and pull requests to avoid duplicate work.
- For a large change or a new analyzer, open an issue first so the approach
  and compatibility impact can be discussed.
- Keep each pull request focused on one problem or one closely related set of
  changes.
- Follow the existing code and documentation style. When in doubt, copy the
  nearest similar implementation.

## Development setup

You need:

- Rust stable (edition 2021)
- The Go version in [`.go-version`](.go-version) on `PATH`
- Git

Build the CLI:

```bash
cargo build --release -p guff-lint
```

Run the tests for the crate you changed:

```bash
cargo test -p <crate-name>
```

For changes that affect analysis, diagnostics, settings, positions, or the
compatibility harness, run the relevant parity gates before opening a pull
request:

```bash
./compat/run.sh --isolate --linter <name>
./compat/run.sh --isolate
```

The full pre-commit gate and repository conventions are documented in
[`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md). For analyzer or parity work,
also read [`docs/COMPAT-HARDENING.md`](docs/COMPAT-HARDENING.md).

## Reporting bugs

Use the bug report form and include:

- `guff version` output
- Operating system and architecture
- Go version
- The exact command you ran
- The relevant `.golangci.yml` or `.guff.yml` excerpt
- Expected and actual behavior
- The smallest Go example that reproduces the problem

Remove secrets and private source code from logs and configuration excerpts.

## Reporting golangci-lint parity differences

Use the parity report form when guff and golangci-lint produce different
findings for the same code and configuration. Include:

- The linter name
- guff and golangci-lint versions
- The shared configuration
- A minimal Go reproduction
- The complete finding from each tool
- Whether guff is missing a finding, reporting an extra finding, or reporting
  the same finding at a different position or with a different message

A minimal reproduction is much more useful than a diff from a large private
repository.

## Pull requests

In the pull request description:

- Explain the problem and the change.
- List the tests and compatibility checks you ran.
- Call out any behavior, configuration, output-format, or performance impact.
- Update documentation when user-visible behavior changes.
- Add or update tests for analyzer and CLI behavior changes.

Prefer fixing guff over adding compatibility allowlist entries. Allowlists are
reserved for documented gaps that cannot be fixed in the same change.

## Security issues

Do not report vulnerabilities in a public issue. Follow
[`SECURITY.md`](SECURITY.md).

## License

By contributing, you agree that your contribution is licensed under the
project's [GPL-3.0 license](LICENSE), unless you clearly state otherwise in
the pull request.
