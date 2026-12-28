//! golangci-lint's `goutil.CheckGoVersion`: `run.go`, configured or detected,
//! has to be a version, and not one newer than the Go golangci-lint was built
//! with.

use std::sync::LazyLock;

use guff_analysis::code::UPSTREAM_BUILD_GO;
use regex::Regex;

/// `TrimGoVersion`'s pattern. It is not anchored: `x1.22.3y` is `1.22`.
static PATCH_OR_PRERELEASE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([0-9]\.[0-9]+)(?:\.[0-9]+|[a-z]+[0-9])").unwrap());

/// hashicorp/go-version's `VersionRegexpRaw` (v1.9.0).
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^v?([0-9]+(?:\.[0-9]+)*?)",
        r"(?:-[0-9]+[0-9A-Za-z\-~]*(?:\.[0-9A-Za-z\-~]+)*",
        r"|-?[A-Za-z\-~]+[0-9A-Za-z\-~]*(?:\.[0-9A-Za-z\-~]+)*)?",
        r"(?:\+[0-9A-Za-z\-~]+(?:\.[0-9A-Za-z\-~]+)*)?$",
    ))
    .unwrap()
});

/// `CheckGoVersion`; the error is upstream's text.
pub(crate) fn check_go_version(target: &str) -> Result<(), String> {
    let build = lang(UPSTREAM_BUILD_GO);
    let built = segments(build.trim_start_matches("go"))?;
    // A pre-release of the build version is older than it, so the numbers
    // alone decide.
    if built < segments(trim_go_version(target))? {
        return Err(format!(
            "the Go language version ({build}) used to build golangci-lint is lower than \
             the targeted Go version ({target})"
        ));
    }
    Ok(())
}

/// `version.Lang` of a release: `go1.27.4` is `go1.27`.
fn lang(release: &str) -> &str {
    release.match_indices('.').nth(1).map_or(release, |(patch, _)| &release[..patch])
}

/// `TrimGoVersion`: only `M.m` of a version with a patch or a pre-release.
fn trim_go_version(v: &str) -> &str {
    PATCH_OR_PRERELEASE.captures(v).map_or(v, |c| c.get(1).unwrap().as_str())
}

/// The numbers of `hcversion.NewVersion(v)`, padded to three.
fn segments(v: &str) -> Result<Vec<i64>, String> {
    let numbers = VERSION.captures(v).ok_or_else(|| format!("malformed version: {v}"))?;
    let mut segments = numbers[1]
        .split('.')
        .map(|n| {
            n.parse().map_err(|_| {
                format!(
                    "error parsing version: strconv.ParseInt: parsing \"{n}\": value out of range"
                )
            })
        })
        .collect::<Result<Vec<i64>, _>>()?;
    segments.resize(segments.len().max(3), 0);
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Upstream's `TestTrimGoVersion`, and forms measured with 2.16.0.
    #[test]
    fn trims_to_major_minor() {
        for (v, want) in [
            ("", ""),
            ("1.22", "1.22"),
            ("1.22.0", "1.22"),
            ("1.22rc1", "1.22"),
            ("1.22alpha1", "1.22"),
            ("1.22beta1", "1.22"),
            ("1.22.0-rc1", "1.22"),
            ("go1.22", "go1.22"),
            ("go1.22.3", "1.22"),
            ("x1.22.3y", "1.22"),
            ("21.28.1", "1.28"),
            ("1.22-foo", "1.22-foo"),
            ("1.22rc", "1.22rc"),
        ] {
            assert_eq!(trim_go_version(v), want, "{v:?}");
        }
    }

    /// None of these depends on the Go of the pinned golangci-lint.
    #[test]
    fn accepts_what_upstream_accepts() {
        for v in [
            "1", "0", "1.3", "1.19", "1.19.1", "1.19.0-rc1", "v1.22", "1.22-foo", "1.22+x", "01.22",
            "1.22rc", "1.22~a", "go1.22.3", "1.22.3 ", "1.22.9.4",
        ] {
            assert_eq!(check_go_version(v), Ok(()), "{v:?}");
        }
        assert_eq!(check_go_version(UPSTREAM_BUILD_GO), Ok(()));
        let build = lang(UPSTREAM_BUILD_GO).trim_start_matches("go");
        assert_eq!(check_go_version(build), Ok(()));
        assert_eq!(check_go_version(&format!("{build}-foo")), Ok(()));
        assert_eq!(check_go_version(&format!("{build}.99")), Ok(()));
    }

    #[test]
    fn refuses_malformed_versions() {
        for v in [
            "abc", "go1.22", "1.x", " ", "1.22 ", " 1.22", "1.", ".5", "1..2", "-1", "1.22.x",
            "1.22.~a", "devel", "١.٢٢", "1.2٣.4", "1.22\n",
        ] {
            assert_eq!(check_go_version(v), Err(format!("malformed version: {v}")), "{v:?}");
        }
        assert_eq!(
            check_go_version("1.99999999999999999999").unwrap_err(),
            "error parsing version: strconv.ParseInt: parsing \"99999999999999999999\": \
             value out of range"
        );
    }

    #[test]
    fn refuses_versions_newer_than_the_build() {
        let build = lang(UPSTREAM_BUILD_GO);
        for v in ["1.999", "1.999.0", "1.999rc1", "1.999-foo", "1.999+x", "v1.999", "2", "1000"] {
            assert_eq!(
                check_go_version(v),
                Err(format!(
                    "the Go language version ({build}) used to build golangci-lint is lower than \
                     the targeted Go version ({v})"
                )),
            );
        }
    }

    #[test]
    fn lang_drops_the_patch() {
        assert_eq!(lang("go1.27.4"), "go1.27");
        assert_eq!(lang("go1.27"), "go1.27");
    }
}
