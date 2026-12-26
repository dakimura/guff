//! Spelling correction engine (port of `misspell/replace.go`).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};

use rustc_hash::FxHashMap;

use crate::case::{apply_case, case_style, fold, go_lower, CaseStyle};
use crate::comments::comment_spans;
use crate::notwords::remove_not_words;
use crate::options::Options;

/// Word characters matching golangci/misspell's `[a-zA-Z0-9']+`.
#[inline]
fn is_word_byte(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'\'')
}

static DICT_MAIN: LazyLock<Vec<(Box<str>, Box<str>)>> =
    LazyLock::new(|| load_dict_tsv(include_str!("../data/dict_main.tsv")));
static DICT_US: LazyLock<Vec<(Box<str>, Box<str>)>> =
    LazyLock::new(|| load_dict_tsv(include_str!("../data/dict_us.tsv")));
static DICT_UK: LazyLock<Vec<(Box<str>, Box<str>)>> =
    LazyLock::new(|| load_dict_tsv(include_str!("../data/dict_uk.tsv")));

/// Default golangci/misspell replacer (DictMain + US locale, no extras/ignores).
/// Shared across packages — building the ~30k-entry map once instead of once
/// per package is the main cold-analyze win for this linter.
static DEFAULT_US: LazyLock<Replacer> =
    LazyLock::new(|| Replacer::build(DICT_MAIN.iter().chain(DICT_US.iter()), &[]));

/// DictMain only (empty locale, no extras/ignores).
static DEFAULT_MAIN: LazyLock<Replacer> =
    LazyLock::new(|| Replacer::build(DICT_MAIN.iter(), &[]));

/// DictMain + UK locale.
static DEFAULT_UK: LazyLock<Replacer> =
    LazyLock::new(|| Replacer::build(DICT_MAIN.iter().chain(DICT_UK.iter()), &[]));

/// What a replacer with `ignore-rules` or `extra-words` is built from, already
/// normalized. `Options::mode` is left out: it picks the text to scan, not the
/// words to look for.
#[derive(Clone, PartialEq, Eq, Hash)]
struct DictKey {
    /// Upper-cased.
    locale: String,
    /// Lower-cased `(typo, correction)` pairs, in the order of the settings.
    extra: Vec<(Box<str>, Box<str>)>,
    /// Case-folded.
    ignore: Vec<String>,
}

type DictSlot = Arc<OnceLock<Replacer>>;

/// Replacers built from settings, one per distinct [`DictKey`]. Keyed rather
/// than a single `OnceLock` because `--watch` can reload the configuration.
static CONFIGURED: LazyLock<Mutex<HashMap<DictKey, DictSlot>>> = LazyLock::new(Mutex::default);

/// A single spelling correction in a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diff {
    pub line: usize,
    pub column: usize,
    pub original: String,
    pub corrected: String,
}

/// One dictionary key.
///
/// A key can appear more than once: `AddRuleList` appends the locale list to
/// `DictMain` without checking for duplicates, and the two halves of upstream
/// then disagree on purpose. `Compile` builds `corrected` with a plain map
/// assignment, so **the last** value wins there, while the trie's `add` keeps
/// the **first** (`if t.priority == 0`). Both are needed: the engine writes
/// `first`, and `recheckLine` compares its output against `last`.
#[derive(Clone, Debug)]
struct Entry {
    /// Position of the first pair with this key in the concatenated rule list.
    /// Upstream's trie gives earlier pairs the higher priority, so this is what
    /// decides which of two overlapping keys wins — *not* their length.
    index: u32,
    /// Value of that first pair: what the engine writes when this key matches.
    first: Box<str>,
    /// Value of the last pair, when it differs from `first`.
    last: Option<Box<str>>,
}

impl Entry {
    /// What `corrected[word]` answers.
    fn corrected(&self) -> &str {
        self.last.as_deref().unwrap_or(&self.first)
    }
}

/// Spelling replacer backed by golangci/misspell dictionaries.
#[derive(Clone)]
pub struct Replacer {
    /// Keyed by bytes: the engine looks at every position of a line, also inside
    /// a multi-byte character.
    entries: Arc<FxHashMap<Box<[u8]>, Entry>>,
    /// Longest key, so the prefix scan stops instead of walking the word.
    max_key_len: usize,
    /// Shortest key. `correction_for` needs the whole word to be a key, so a
    /// word outside `min_key_len..=max_key_len` is skipped before casing and
    /// hashing — most identifiers in a Go file (`i`, `err`, `ctx`) are.
    min_key_len: usize,
}

impl Replacer {
    /// Default replacer using `DictMain` + US locale (golangci/misspell default).
    pub fn new() -> Self {
        DEFAULT_US.clone()
    }

    /// The replacer for golangci-lint `linters.settings.misspell`.
    ///
    /// Called once per package, while upstream calls `createMisspellReplacer`
    /// once, in `New`. Each distinct dictionary is therefore built once per
    /// process and shared; building one walks all ~30k rules.
    pub fn from_options(options: &Options) -> Self {
        if options.extra_words.is_empty() && options.ignore_words.is_empty() {
            match options.locale.to_ascii_uppercase().as_str() {
                "US" => return DEFAULT_US.clone(),
                "" => return DEFAULT_MAIN.clone(),
                "UK" | "GB" => return DEFAULT_UK.clone(),
                _ => {}
            }
        }

        let key = DictKey {
            locale: options.locale.to_ascii_uppercase(),
            extra: options
                .extra_words
                .iter()
                .filter(|w| !w.typo.is_empty() && !w.correction.is_empty())
                .map(|w| {
                    (
                        go_lower(&w.typo).into_boxed_str(),
                        go_lower(&w.correction).into_boxed_str(),
                    )
                })
                .collect(),
            ignore: options
                .ignore_words
                .iter()
                .map(|w| fold(w))
                .collect(),
        };
        let slot = {
            let mut map = CONFIGURED.lock().unwrap_or_else(PoisonError::into_inner);
            match map.get(&key) {
                Some(slot) => Arc::clone(slot),
                None => Arc::clone(map.entry(key.clone()).or_default()),
            }
        };
        // Built outside the map's lock: packages that ask for the same
        // dictionary meanwhile wait for this one instead of building their own.
        slot.get_or_init(|| Self::from_key(&key)).clone()
    }

    fn from_key(key: &DictKey) -> Self {
        // `appendExtraWords` is another `AddRuleList`, so the extra pairs land
        // after the locale list and carry the lowest priority. `RemoveRule`
        // then drops every pair with a matching key, which is why the ignore
        // list is applied to the built map rather than folded into the order.
        let dict: &[(Box<str>, Box<str>)] = match key.locale.as_str() {
            "US" => &DICT_US,
            "UK" | "GB" => &DICT_UK,
            _ => &[],
        };
        Self::build(
            DICT_MAIN.iter().chain(dict.iter()).chain(key.extra.iter()),
            &key.ignore,
        )
    }

    fn build<'a, I>(pairs: I, ignore: &[String]) -> Self
    where
        I: Iterator<Item = &'a (Box<str>, Box<str>)>,
    {
        let mut entries: FxHashMap<Box<[u8]>, Entry> = FxHashMap::default();
        let mut max_key_len = 0usize;
        let mut min_key_len = usize::MAX;
        for (index, (key, value)) in pairs.enumerate() {
            let ignored = |key: &str| ignore.iter().any(|w| w == key);
            // The keys are lower-cased, which is folded already if ASCII.
            if ignored(key) || (!key.is_ascii() && ignored(&fold(key))) {
                continue;
            }
            match entries.get_mut(key.as_bytes()) {
                Some(existing) => {
                    existing.last = (value != &existing.first).then(|| value.clone());
                }
                None => {
                    max_key_len = max_key_len.max(key.len());
                    min_key_len = min_key_len.min(key.len());
                    entries.insert(
                        key.as_bytes().into(),
                        Entry {
                            index: index as u32,
                            first: value.clone(),
                            last: None,
                        },
                    );
                }
            }
        }
        Self {
            entries: Arc::new(entries),
            max_key_len,
            min_key_len,
        }
    }

    /// `genericReplacer.WriteString`: append `text` to `out` with every
    /// replacement made.
    ///
    /// Left to right, non-overlapping; at each position the winner is the
    /// **highest-priority** key that matches there, which is the one written
    /// earliest in the rule list — not the longest. That is the whole reason
    /// upstream stays quiet on `normalise`: `DictMain`'s `normalis → normals`
    /// is written before `DictAmerican`'s `normalise → normalize`, so the
    /// prefix wins and the word becomes `normalse`.
    ///
    /// Keys match without regard to case, and each match is written in the case
    /// of the text it replaces.
    fn engine_replace(&self, text: &[u8], out: &mut Vec<u8>) {
        let lower = text.to_ascii_lowercase();
        let mut i = 0;
        while i < text.len() {
            let limit = (text.len() - i).min(self.max_key_len);
            let mut best: Option<(&Entry, usize)> = None;
            for len in self.min_key_len..=limit {
                if let Some(e) = self.entries.get(&lower[i..i + len]) {
                    if best.is_none_or(|(b, _)| e.index < b.index) {
                        best = Some((e, len));
                    }
                }
            }
            match best {
                Some((e, len)) => {
                    let style = case_style(&text[i..i + len]);
                    out.extend_from_slice(apply_case(&e.first, style).as_bytes());
                    i += len;
                }
                None => {
                    out.push(text[i]);
                    i += 1;
                }
            }
        }
    }

    /// What upstream would report for `word`, or `None`.
    ///
    /// `recheckLine` runs the whole engine over the word and reports only when
    /// the result is the word's own correction:
    ///
    /// ```go
    /// if StringEqualFold(r.corrected[strings.ToLower(word)], newword) { …report… }
    /// // Word got corrected into something unknown. Ignore it
    /// ```
    ///
    /// Looking the word up in a single merged map — which is what guff did —
    /// skips that check, and reports the 97 `locale: US` words (11 for UK) that
    /// an earlier `DictMain` prefix rule swallows.
    fn correction_for(&self, word: &str) -> Option<String> {
        if word.len() < self.min_key_len || word.len() > self.max_key_len {
            return None;
        }
        // Dict keys are lowercase; skip the alloc when the word already is.
        let entry = if word.bytes().any(|b| b.is_ascii_uppercase()) {
            self.entries.get(word.to_ascii_lowercase().as_bytes())?
        } else {
            self.entries.get(word.as_bytes())?
        };
        if case_style(word.as_bytes()) == CaseStyle::Unknown {
            return None;
        }
        let mut new_word = Vec::with_capacity(word.len() + 4);
        self.engine_replace(word.as_bytes(), &mut new_word);
        let new_word = String::from_utf8(new_word).ok()?;
        (new_word != word && new_word.eq_ignore_ascii_case(entry.corrected())).then_some(new_word)
    }

    /// Find misspellings in `input` (default golangci mode: full file as plain
    /// text). Port of `Replace`.
    pub fn find_diffs(&self, input: &str) -> Vec<Diff> {
        let mut diffs = Vec::new();
        for (line_idx, line) in input.split_inclusive('\n').enumerate() {
            let whole = 0..line.len();
            self.recheck_line(line, line_idx + 1, std::slice::from_ref(&whole), &mut diffs);
        }
        diffs
    }

    /// Find misspellings for `mode: restricted`. Port of `ReplaceGo`.
    ///
    /// Only comments are corrected, but a line whose comment changed is then
    /// rechecked **whole**, so misspellings in its code are reported as well.
    pub fn find_diffs_in_comments(&self, input: &str) -> Vec<Diff> {
        let spans = comment_spans(input);
        let mut spans = spans.as_slice();
        let mut diffs = Vec::new();
        let mut on_line: Vec<Range<usize>> = Vec::new();
        let mut line_start = 0;
        for (line_idx, line) in input.split_inclusive('\n').enumerate() {
            let line_end = line_start + line.len();
            while spans.first().is_some_and(|s| s.end <= line_start) {
                spans = &spans[1..];
            }
            if spans.is_empty() {
                break;
            }
            on_line.clear();
            on_line.extend(spans.iter().take_while(|s| s.start < line_end).map(|s| {
                s.start.max(line_start) - line_start..s.end.min(line_end) - line_start
            }));
            if !on_line.is_empty() {
                self.recheck_line(line, line_idx + 1, &on_line, &mut diffs);
            }
            line_start = line_end;
        }
        diffs
    }

    /// Append the misspellings of `line` (with its newline), if the engine
    /// changes it. `corrected` is the parts of the line the engine runs over.
    ///
    /// Upstream runs the engine first and `recheckLine` on the lines it changed.
    /// The words are the cheap half here, so they go first.
    fn recheck_line(
        &self,
        line: &str,
        line_num: usize,
        corrected: &[Range<usize>],
        diffs: &mut Vec<Diff>,
    ) {
        let before = diffs.len();
        self.diffs_in_line(line, line_num, diffs);
        if diffs.len() == before {
            return;
        }
        let bytes = line.as_bytes();
        let mut output = Vec::with_capacity(bytes.len() + 8);
        let mut last = 0;
        for part in corrected {
            output.extend_from_slice(&bytes[last..part.start]);
            self.engine_replace(&bytes[part.clone()], &mut output);
            last = part.end;
        }
        output.extend_from_slice(&bytes[last..]);
        if output == bytes {
            diffs.truncate(before);
        }
    }

    /// Port of `recheckLine`.
    fn diffs_in_line(&self, line: &str, line_num: usize, out: &mut Vec<Diff>) {
        let redacted = remove_not_words(line);
        // Scan the redacted view so URL/path/email spans are skipped, but
        // report substrings from the original line (same byte ranges).
        let bytes = redacted.as_bytes();
        debug_assert_eq!(bytes.len(), line.len());
        let mut i = 0;
        while i < bytes.len() {
            if !is_word_byte(bytes[i]) {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < bytes.len() && is_word_byte(bytes[i]) {
                i += 1;
            }
            // Word spans are ASCII `[a-zA-Z0-9']+`; same range is valid UTF-8 in `line`.
            let word = &line[start..i];
            let Some(corrected) = self.correction_for(word) else {
                continue;
            };
            out.push(Diff {
                line: line_num,
                column: start,
                original: word.to_string(),
                corrected,
            });
        }
    }
}

impl Default for Replacer {
    fn default() -> Self {
        Self::new()
    }
}

/// Parse a dictionary **in file order**: the order is the priority, so this
/// cannot be a map.
fn load_dict_tsv(data: &str) -> Vec<(Box<str>, Box<str>)> {
    data.lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(typo, correction)| (typo.into(), correction.into()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::{ExtraWord, Options};

    #[test]
    fn replace_common_typos() {
        let r = Replacer::new();
        let cases = [
            ("I live in Amercia", "America"),
            ("grill brocoli now", "broccoli"),
            ("There is a zeebra", "zebra"),
            ("ten fiels", "fields"),
            ("Closeing Time", "Closing"),
            ("closeing Time", "closing"),
            (" TOOD: foobar", "TODO"),
            (" preceed ", "precede"),
            ("functionallity", "functionality"),
        ];
        for (input, want_word) in cases {
            let diffs = r.find_diffs(input);
            assert!(
                diffs.iter().any(|d| d.corrected == want_word),
                "input {input:?}: want correction {want_word:?}, got {diffs:?}"
            );
        }
    }

    #[test]
    fn an_earlier_prefix_rule_silences_the_locale_word() {
        // golangci-lint reports none of these with `locale: US`, because
        // `DictMain` carries a correction for a *prefix* of each one earlier in
        // the rule list — `capitalis→capitals`, `criticis→critics`,
        // `crystallis→crystals`, `energis→energies`, `normalis→normals` — and
        // the trie takes the earlier rule, not the longer one. The word then
        // corrects into something that is not its own correction, and
        // `recheckLine` drops it.
        //
        // guff merged main and locale into one map and looked the whole word up,
        // so it reported all of them: two turned up on external-dns
        // (`normalise`, `normalises`), and the dictionaries carry 97 such words
        // for US and 11 for UK.
        let r = Replacer::new();
        for word in [
            "capitalise",
            "criticise",
            "crystallise",
            "energise",
            "normalise",
            "normalises",
        ] {
            assert!(
                r.find_diffs(&format!("// {word} here")).is_empty(),
                "{word} must be silent: {:?}",
                r.find_diffs(&format!("// {word} here"))
            );
        }
        // Controls: British spellings with no earlier prefix rule, and a plain
        // `DictMain` typo. All of these upstream does report.
        for (word, want) in [
            ("analyse", "analyze"),
            ("colour", "color"),
            ("behaviour", "behavior"),
            ("organise", "organize"),
            ("recognise", "recognize"),
            ("seperate", "separate"),
        ] {
            let diffs = r.find_diffs(&format!("// {word} here"));
            assert_eq!(diffs.len(), 1, "{word}: {diffs:?}");
            assert_eq!(diffs[0].corrected, want, "{word}");
        }
    }

    #[test]
    fn engine_replace_takes_the_earlier_rule_not_the_longer_one() {
        let r = Replacer::new();
        let engine = |text: &str| {
            let mut out = Vec::new();
            r.engine_replace(text.as_bytes(), &mut out);
            String::from_utf8(out).unwrap()
        };
        // `normalis` (DictMain) beats `normalise` (DictAmerican) and leaves the
        // trailing `e` behind — which is not `normalize`, so nothing is
        // reported for the word.
        assert_eq!(engine("normalise"), "normalse");
        // A word whose own rule is the earliest match replaces whole.
        assert_eq!(engine("analyse"), "analyze");
        // A word with no rule at all is copied through byte by byte.
        assert_eq!(engine("endpoint"), "endpoint");
        // Each match keeps the case of the text it replaces.
        assert_eq!(engine("\u{e9} Analyse ANALYSE aNalyse"), "\u{e9} Analyze ANALYZE analyze");
    }

    #[test]
    fn locale_none_reports_neither_the_shadowed_word_nor_the_plain_british_one() {
        // Without a locale there is no `normalise` rule to be shadowed and no
        // `analyse` rule either, so the whole family is silent — the shadowing
        // only bites once a locale list is appended.
        let r = Replacer::from_options(&Options::default());
        assert!(r.find_diffs("// normalise and analyse").is_empty());
        assert!(!r.find_diffs("// seperate").is_empty());
    }

    #[test]
    fn clean_text_has_no_diffs() {
        let r = Replacer::new();
        assert!(r.find_diffs("foo other bar").is_empty());
    }

    #[test]
    fn uk_locale_prefers_british_spelling() {
        let r = Replacer::from_options(&Options {
            locale: "UK".into(),
            ..Options::default()
        });
        let diffs = r.find_diffs("favorite color");
        assert!(diffs.iter().any(|d| d.corrected == "favourite"));
        assert!(diffs.iter().any(|d| d.corrected == "colour"));
    }

    #[test]
    fn ignore_words_skip_corrections() {
        let r = Replacer::from_options(&Options {
            locale: "US".into(),
            ignore_words: vec!["amercia".into()],
            ..Options::default()
        });
        assert!(r.find_diffs("Amercia").is_empty());
    }

    #[test]
    fn extra_words_add_corrections() {
        let r = Replacer::from_options(&Options {
            extra_words: vec![ExtraWord {
                typo: "iff".into(),
                correction: "if".into(),
            }],
            ..Options::default()
        });
        let diffs = r.find_diffs("iff x");
        assert!(diffs.iter().any(|d| d.corrected == "if"));
    }

    #[test]
    fn restricted_mode_checks_comments_only() {
        let r = Replacer::new();
        let input = "package p\n// grill brocoli now\nvar x = \"Amercia\"\n";
        let diffs = r.find_diffs_in_comments(input);
        assert!(diffs.iter().any(|d| d.corrected == "broccoli"));
        assert!(!diffs.iter().any(|d| d.original == "Amercia"));
    }

    /// `(line, original)` of what `mode: restricted` reports.
    fn restricted(input: &str) -> Vec<(usize, String)> {
        Replacer::new()
            .find_diffs_in_comments(input)
            .into_iter()
            .map(|d| (d.line, d.original))
            .collect()
    }

    #[test]
    fn restricted_mode_rechecks_the_whole_line() {
        let both = |line| vec![(line, "Amercia".to_string()), (line, "brocoli".to_string())];
        assert_eq!(restricted("\nx(\"Amercia\") // brocoli\n"), both(2));
        // The comment changes the line without being reported itself.
        for comment in ["https://a.example/brocoli", "xbrocoli", "BroColi", "normalise"] {
            assert_eq!(
                restricted(&format!("x(\"Amercia\") // {comment}\n")),
                [(1, "Amercia".to_string())],
                "{comment}"
            );
        }
        // Only the changed lines of a block comment, and each line once.
        assert_eq!(
            restricted("x(\"Amercia\") /* a\nb */ x(\"Amercia\"); /* brocoli */ // c\n"),
            both(2)
        );
        assert!(restricted("x(\"Amercia\") // broccoli\n").is_empty());
    }

    #[test]
    fn default_us_reuses_shared_map() {
        let a = Replacer::new();
        let b = Replacer::from_options(&Options {
            locale: "US".into(),
            ..Options::default()
        });
        assert!(Arc::ptr_eq(&a.entries, &b.entries));
    }

    #[test]
    fn empty_locale_reuses_main_only_map() {
        let a = Replacer::from_options(&Options::default());
        let b = Replacer::from_options(&Options {
            locale: String::new(),
            ..Options::default()
        });
        assert!(Arc::ptr_eq(&a.entries, &b.entries));
        assert!(!Arc::ptr_eq(&a.entries, &Replacer::new().entries));
    }

    #[test]
    fn configured_dictionaries_are_built_once_and_not_mixed_up() {
        let opts = |locale: &str, ignore: &str, typo: &str, correction: &str| Options {
            locale: locale.into(),
            ignore_words: vec![ignore.into()],
            extra_words: vec![ExtraWord {
                typo: typo.into(),
                correction: correction.into(),
            }],
            ..Options::default()
        };
        let base = opts("US", "amercia", "iff", "if");
        let a = Replacer::from_options(&base);
        // Same dictionary: equal settings, another case, another mode.
        for same in [
            base.clone(),
            opts("us", "Amercia", "IFF", "If"),
            Options {
                mode: "restricted".into(),
                ..base.clone()
            },
        ] {
            assert!(Arc::ptr_eq(
                &a.entries,
                &Replacer::from_options(&same).entries
            ));
        }
        // Another dictionary: one setting differs at a time.
        let text = "amercia seperate iff colour color";
        let words = |o: &Options| -> Vec<String> {
            Replacer::from_options(o)
                .find_diffs(text)
                .into_iter()
                .map(|d| d.corrected)
                .collect()
        };
        for _ in 0..2 {
            assert_eq!(words(&base), ["separate", "if", "color"]);
            assert_eq!(
                words(&opts("UK", "amercia", "iff", "if")),
                ["separate", "if", "colour"]
            );
            assert_eq!(
                words(&opts("US", "seperate", "iff", "if")),
                ["america", "if", "color"]
            );
            assert_eq!(
                words(&opts("US", "amercia", "iff", "when")),
                ["separate", "when", "color"]
            );
            assert_eq!(
                words(&opts("US", "amercia", "ifff", "if")),
                ["separate", "color"]
            );
        }
    }
}
