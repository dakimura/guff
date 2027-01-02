//! Regexes that come from the configuration, compiled once per process.
//!
//! An analyzer's `run` is called once per package, and upstream linters
//! compile their settings' patterns once, in `New`. A port that compiles them
//! in `run` pays for the compilation in every package: `importas` with
//! cluster-api's 33 aliases spent 2.8% of the whole run on it
//! (PERF_TASKS_V9 §V9-125).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use regex::Regex;

type Slot = Arc<OnceLock<Result<Regex, regex::Error>>>;

/// `Regex::new(pattern)`, remembered for the life of the process.
///
/// The answer depends on nothing but `pattern`, so sharing it cannot change
/// what a caller sees. Meant for patterns out of the settings, whose number is
/// bounded; a pattern built from the analysed source would grow the map.
///
/// The clone handed out shares the compiled program but has a scratch-space
/// pool of its own, so packages analysed in parallel do not contend on one.
pub fn cached_regex(pattern: &str) -> Result<Regex, regex::Error> {
    static CACHE: OnceLock<Mutex<HashMap<String, Slot>>> = OnceLock::new();
    let slot = {
        let mut map = CACHE
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        match map.get(pattern) {
            Some(slot) => Arc::clone(slot),
            None => Arc::clone(map.entry(pattern.to_string()).or_default()),
        }
    };
    // Compiled outside the map's lock: two patterns compile in parallel, and a
    // second caller for the same one waits for the first.
    slot.get_or_init(|| Regex::new(pattern)).clone()
}

/// `regexp.Compile(pattern)` for a pattern out of the settings: what compiles,
/// what it matches and the error are Go's (see `guff_gostd::regexp::to_rust`).
/// Remembered as in [`cached_regex`].
///
/// [`Regex::as_str`] of the result is the converted pattern, so a message has to
/// print the one it was given.
pub fn cached_go_regex(pattern: &str) -> Result<Regex, String> {
    static CACHE: OnceLock<Mutex<HashMap<String, Result<Regex, String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(hit) = cache.lock().unwrap_or_else(PoisonError::into_inner).get(pattern) {
        return hit.clone();
    }
    let compiled = compile_go(pattern);
    let mut map = cache.lock().unwrap_or_else(PoisonError::into_inner);
    map.entry(pattern.to_string()).or_insert(compiled).clone()
}

fn compile_go(pattern: &str) -> Result<Regex, String> {
    use guff_gostd::regexp::{compile_bytes, to_rust, CompileResult};
    if let CompileResult::Invalid(message) = compile_bytes(pattern.as_bytes()) {
        return Err(String::from_utf8_lossy(&message).into_owned());
    }
    if let Some(regex) = to_rust(pattern).and_then(|p| cached_regex(&p).ok()) {
        return Ok(regex);
    }
    // Nested too deeply for the port, or for the `regex` crate once converted
    // (some 60 groups). The `regex` crate's reading is better than no pattern.
    cached_regex(pattern).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_like_regex_new_every_time() {
        for _ in 0..2 {
            assert!(cached_regex("^a+$").unwrap().is_match("aaa"));
            assert!(!cached_regex("^b+$").unwrap().is_match("aaa"));
            assert_eq!(
                cached_regex("(").unwrap_err().to_string(),
                Regex::new("(").unwrap_err().to_string()
            );
        }
    }

    #[test]
    fn go_patterns_match_as_in_go() {
        for _ in 0..2 {
            assert!(!cached_go_regex(r"^\w$").unwrap().is_match("é"));
            assert!(cached_go_regex(r"^\Qa{,2}\E$").unwrap().is_match("a{,2}"));
            assert_eq!(
                cached_go_regex("(").unwrap_err(),
                "error parsing regexp: missing closing ): `(`"
            );
            // Compiles in Rust only.
            assert!(cached_go_regex(r"(?x)a").is_err());
        }
        // Past what the converted pattern can nest.
        let deep = format!("{}a{}", "(".repeat(120), ")".repeat(120));
        assert!(cached_go_regex(&deep).unwrap().is_match("a"));
    }
}
