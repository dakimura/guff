//! `github.com/Masterminds/semver/v3` v3.5.0: the version constraints of
//! gomodguard. The grammar is this library's own (`||`, `x`, `~`, `^`, hyphen
//! ranges, "and" by space or comma), so the `semver` crate does not do.

use std::cmp::Ordering;

use guff_analysis::regex_cache::cached_go_regex;
use guff_gostd::strconv::{num_error, parse_uint, quote};
use regex::Regex;

const MAX_CONSTRAINT_LEN: usize = 512;
const MAX_CONSTRAINT_GROUPS: usize = 32;
const MAX_VERSION_LEN: usize = 256;

/// `cvRegex`. The `|` in the classes is upstream's, and matches a `|`.
const CV: &str = concat!(
    r"v?([0-9|x|X|\*]+)(\.[0-9|x|X|\*]+)?(\.[0-9|x|X|\*]+)?",
    r"(-([0-9A-Za-z\-]+(\.[0-9A-Za-z\-]+)*))?",
    r"(\+([0-9A-Za-z\-]+(\.[0-9A-Za-z\-]+)*))?"
);
const OPS: &str = r"=||!=|>|<|>=|=>|<=|=<|~|~>|\^";
/// `looseSemVerRegex`.
const VERSION: &str = concat!(
    r"^v?([0-9]+)(\.[0-9]+)?(\.[0-9]+)?",
    r"(-([0-9A-Za-z\-]+(\.[0-9A-Za-z\-]+)*))?",
    r"(\+([0-9A-Za-z\-]+(\.[0-9A-Za-z\-]+)*))?$"
);

fn regex(pattern: &str) -> Regex {
    cached_go_regex(pattern).expect("a pattern of semver's own")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: String,
}

impl Version {
    /// `NewVersion`, with its error text.
    pub fn parse(v: &str) -> Result<Self, String> {
        if v.len() > MAX_VERSION_LEN {
            return Err(format!("version string is too long (max {MAX_VERSION_LEN} bytes)"));
        }
        let re = regex(VERSION);
        let m = re.captures(v).ok_or("invalid semantic version")?;
        let segment = |i: usize| match m.get(i) {
            None => Ok(0),
            Some(s) => {
                let s = s.as_str().trim_start_matches('.');
                parse_uint(s, 10, 64)
                    .map_err(|e| format!("error parsing version segment: {}", num_error("ParseUint", s, e)))
            }
        };
        let (major, minor, patch) = (segment(1)?, segment(2)?, segment(3)?);
        let pre = m.get(5).map_or("", |p| p.as_str());
        // `validatePrerelease`; the regexp leaves only this to refuse.
        if pre.split('.').any(|p| p.len() > 1 && p.starts_with('0') && p.bytes().all(|b| b.is_ascii_digit())) {
            return Err("version segment starts with 0".to_string());
        }
        Ok(Self { major, minor, patch, pre: pre.to_string() })
    }

    fn compare(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(o.major, o.minor, o.patch)).then_with(|| {
            match (self.pre.is_empty(), o.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => compare_prerelease(&self.pre, &o.pre),
            }
        })
    }
}

fn compare_prerelease(v: &str, o: &str) -> Ordering {
    let (mut v, mut o) = (v.split('.'), o.split('.'));
    loop {
        let (a, b) = match (v.next(), o.next()) {
            (None, None) => return Ordering::Equal,
            (a, b) => (a.unwrap_or(""), b.unwrap_or("")),
        };
        let number = |s: &str| parse_uint(s, 10, 64).ok();
        // Numbers sort below everything else, and nothing below them.
        let ord = match (a.is_empty(), b.is_empty()) {
            (false, false) => match (number(a), number(b)) {
                (Some(x), Some(y)) => x.cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => a.cmp(b),
            },
            (a, b) => b.cmp(&a),
        };
        if ord.is_ne() {
            return ord;
        }
    }
}

/// `Constraints`: groups joined by "or", each of constraints joined by "and".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constraints(Vec<Vec<Constraint>>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Constraint {
    con: Version,
    orig: String,
    op: String,
    /// Something is missing or an `x`: from the minor version on …
    minor_dirty: bool,
    /// … or only the patch version …
    patch_dirty: bool,
    /// … or either of these, or even the major version.
    dirty: bool,
}

impl Constraints {
    /// `NewConstraint`, with its error text.
    pub fn parse(c: &str) -> Result<Self, String> {
        if c.len() > MAX_CONSTRAINT_LEN {
            return Err(format!("constraint string is too long (max {MAX_CONSTRAINT_LEN} bytes)"));
        }
        let c = rewrite_range(c);
        let ors: Vec<&str> = c.split("||").collect();
        if ors.len() > MAX_CONSTRAINT_GROUPS {
            return Err(format!("too many constraint groups (max {MAX_CONSTRAINT_GROUPS})"));
        }
        let valid = regex(&format!(r"^(\s*({OPS})\s*({CV})\s*)((?:\s+|,\s*)({OPS})\s*({CV})\s*)*$"));
        let find = regex(&format!(r"({OPS})\s*({CV})"));
        let groups = ors.into_iter().map(|group| {
            if !valid.is_match(group) {
                return Err(format!("improper constraint: {}", quote(group)));
            }
            find.find_iter(group).map(|m| Constraint::parse(m.as_str())).collect()
        });
        Ok(Self(groups.collect::<Result<_, _>>()?))
    }

    /// `Check`. A prerelease only meets a group that names a prerelease.
    pub fn check(&self, v: &Version) -> bool {
        self.0.iter().any(|group| {
            (v.pre.is_empty() || group.iter().any(|c| !c.con.pre.is_empty())) && group.iter().all(|c| c.check(v))
        })
    }
}

impl std::fmt::Display for Constraints {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, group) in self.0.iter().enumerate() {
            f.write_str(if i > 0 { " || " } else { "" })?;
            for (j, c) in group.iter().enumerate() {
                write!(f, "{}{}{}", if j > 0 { " " } else { "" }, c.op, c.orig)?;
            }
        }
        Ok(())
    }
}

/// `rewriteRange`: `1.2 - 1.4` is `>= 1.2, <= 1.4 `.
fn rewrite_range(c: &str) -> String {
    let range = regex(&format!(r"\s*({CV})\s+-\s+({CV})\s*"));
    let mut out = c.to_string();
    for m in range.captures_iter(c) {
        out = out.replacen(&m[0], &format!(">= {}, <= {} ", &m[1], &m[11]), 1);
    }
    out
}

impl Constraint {
    /// `parseConstraint`.
    fn parse(c: &str) -> Result<Self, String> {
        let re = regex(&format!(r"^\s*({OPS})\s*({CV})\s*$"));
        let m = re.captures(c).ok_or_else(|| format!("improper constraint: {}", quote(c)))?;
        let part = |i: usize| m.get(i).map_or("", |p| p.as_str());
        let open = |i: usize| matches!(part(i).trim_start_matches('.'), "" | "x" | "X" | "*");
        let pre = part(6);
        let (mut minor_dirty, mut patch_dirty, mut dirty) = (false, false, true);
        let version = if open(3) {
            format!("0.0.0{pre}")
        } else if open(4) {
            minor_dirty = true;
            format!("{}.0.0{pre}", part(3))
        } else if open(5) {
            patch_dirty = true;
            format!("{}{}.0{pre}", part(3), part(4))
        } else {
            dirty = false;
            part(2).to_string()
        };
        let con = Version::parse(&version).map_err(|_| "constraint parser error")?;
        Ok(Self { con, orig: part(2).to_string(), op: part(1).to_string(), minor_dirty, patch_dirty, dirty })
    }

    /// `constraintOps`, past the check for a prerelease they all start with.
    fn check(&self, v: &Version) -> bool {
        let con = &self.con;
        let ord = v.compare(con);
        match self.op.as_str() {
            "" | "=" if self.dirty => self.tilde(v),
            "" | "=" => ord.is_eq(),
            "!=" => self.not_equal(v),
            ">" if self.dirty => match v.major.cmp(&con.major) {
                Ordering::Equal if self.minor_dirty => false,
                Ordering::Equal if self.patch_dirty => v.minor > con.minor,
                Ordering::Equal => ord.is_gt(),
                major => major.is_gt(),
            },
            ">" => ord.is_gt(),
            "<" => ord.is_lt(),
            ">=" | "=>" => ord.is_ge(),
            "<=" | "=<" if self.dirty => {
                v.major < con.major || v.major == con.major && (v.minor <= con.minor || self.minor_dirty)
            }
            "<=" | "=<" => ord.is_le(),
            "~" | "~>" => self.tilde(v),
            _ => self.caret(v),
        }
    }

    fn not_equal(&self, v: &Version) -> bool {
        let con = &self.con;
        if self.dirty {
            if v.major != con.major || v.minor != con.minor && !self.minor_dirty {
                return true;
            }
            if self.minor_dirty {
                return false;
            }
            if v.patch != con.patch && !self.patch_dirty {
                return true;
            }
            if self.patch_dirty {
                return compare_prerelease(&v.pre, &con.pre).is_ne();
            }
        }
        v.compare(con).is_ne()
    }

    fn tilde(&self, v: &Version) -> bool {
        let con = &self.con;
        if v.compare(con).is_lt() {
            return false;
        }
        // `~0.0.0` is any version, and so is `*`.
        if (con.major, con.minor, con.patch) == (0, 0, 0) && !self.minor_dirty && !self.patch_dirty {
            return true;
        }
        v.major == con.major && (v.minor == con.minor || self.minor_dirty)
    }

    fn caret(&self, v: &Version) -> bool {
        let con = &self.con;
        if v.compare(con).is_lt() {
            return false;
        }
        if con.major > 0 || self.minor_dirty {
            return v.major == con.major;
        }
        if v.major > 0 {
            return false;
        }
        if con.minor > 0 || self.patch_dirty {
            return v.minor == con.minor;
        }
        v.minor == 0 && v.patch == con.patch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against v3.5.0.
    #[test]
    fn constraints_print_and_check_as_upstream() {
        for (text, printed, meets, fails) in [
            (">= 1.2,  <1.3", ">=1.2 <1.3", "v1.2.3", "v1.3.0"),
            ("<1 ||>2", "<1 || >2", "v3.0.0", "v2.1.0"),
            ("1.2 - 1.4", ">=1.2 <=1.4", "v1.4.9", "v1.5.0"),
            ("1.x", "1.x", "v1.9.0", "v2.0.0"),
            ("*", "*", "v7.0.0", "v7.0.0-rc.1"),
            ("~1.2.3", "~1.2.3", "v1.2.4", "v1.3.0"),
            ("^0.2", "^0.2", "v0.2.9", "v0.3.0"),
            ("^0.0.3", "^0.0.3", "v0.0.3", "v0.0.4"),
            ("!=1.2", "!=1.2", "v1.3.0", "v1.2.5"),
            (">1", ">1", "v2.0.0", "v1.9.0"),
            ("<=1.2", "<=1.2", "v1.2.9", "v1.3.0"),
            (">=1.0.0-rc.2", ">=1.0.0-rc.2", "v1.0.0-rc.10", "v1.0.0-rc.1"),
            ("=v1.0.0", "=v1.0.0", "v1.0.0+incompatible", "v1.0.1"),
        ] {
            let c = Constraints::parse(text).unwrap();
            assert_eq!(c.to_string(), printed, "{text}");
            assert!(c.check(&Version::parse(meets).unwrap()), "{text} {meets}");
            assert!(!c.check(&Version::parse(fails).unwrap()), "{text} {fails}");
        }
        for (text, err) in [
            ("", "improper constraint: \"\""),
            ("1.2.3.4", "improper constraint: \"1.2.3.4\""),
            (">1 || foo", "improper constraint: \" foo\""),
            ("1|2", "constraint parser error"),
        ] {
            assert_eq!(Constraints::parse(text).unwrap_err(), err);
        }
        assert_eq!(Version::parse("v1.0.0-01").unwrap_err(), "version segment starts with 0");
    }
}
