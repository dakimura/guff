//! Go standard-library ports that more than one guff linter crate needs.
//!
//! The rest of the `gostd` ports live in `guff-staticcheck`, because that is
//! the only crate that calls them: upstream staticcheck validates a constant
//! argument by *running the standard library on it* and reporting
//! `err.Error()` verbatim, so `SA1001`/`SA1002`/`SA1007` need
//! `template`, `time` and `url` ported rather than approximated.
//!
//! `strconv` is here instead because a second crate needs it. `dupword`
//! unquotes a string literal, removes the duplicated word, and quotes the
//! result back — upstream does that with `strconv.Unquote` and `strconv.Quote`,
//! and an approximation would put approximate bytes into somebody's source
//! file. It reported without a fix for that reason alone
//! (COMPAT-HARDENING 続き 61), which is a linter silently doing less because of
//! where a file sits in the crate graph.
//!
//! `regexp` is here because revive needs it as well as `SA1000`: a pattern in
//! the settings is Go's, and the `regex` crate reads some of them differently.
//!
//! `unicode` is here for the same reason: `regexp/syntax` walks
//! `unicode.SimpleFold` orbits, and go/types compares names with
//! `strings.EqualFold`, which walks the same table.
//!
//! The charter is exactly that: a port moves here when a second crate needs it,
//! not on the theory that it might. Every crate that depends on this one pays to build what it holds.

mod isprint_table;
mod regexp_table;
mod simplefold_table;

pub mod regexp;
pub mod strconv;
pub mod unicode;
