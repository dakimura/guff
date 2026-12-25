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
}
