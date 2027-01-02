//! `golines` formatter (`github.com/golangci/golines`), in process.
//!
//! Settings are golangci-lint's `formatters.settings.golines`. Skipping
//! generated files is up to [`crate::runner`].

use crate::native::golines as native;
use crate::runner::FormatError;
use crate::Formatter;

pub const NAME: &str = "golines";

/// Options for [`Golines`] (`formatters.settings.golines`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GolinesOptions {
    /// Target maximum line length (`-m`). Default 100.
    pub max_len: u32,
    /// Tab width in columns (`-t`). Default 4.
    pub tab_len: u32,
    /// Shorten single-line comments (`--shorten-comments`). Default false.
    pub shorten_comments: bool,
    /// Align / reformat struct tags (`--reformat-tags`). Default true.
    pub reformat_tags: bool,
    /// Split chained methods on dots (`--chain-split-dots`). Default true.
    pub chain_split_dots: bool,
}

impl Default for GolinesOptions {
    fn default() -> Self {
        Self {
            max_len: 100,
            tab_len: 4,
            shorten_comments: false,
            reformat_tags: true,
            chain_split_dots: true,
        }
    }
}

/// Shortens long lines, and aligns struct tags.
#[derive(Debug, Clone, Default)]
pub struct Golines {
    options: GolinesOptions,
}

impl Golines {
    pub fn new(options: GolinesOptions) -> Self {
        Self { options }
    }
}

impl Formatter for Golines {
    fn name(&self) -> &str {
        NAME
    }

    fn options_fingerprint(&self) -> String {
        let GolinesOptions { max_len, tab_len, shorten_comments, reformat_tags, chain_split_dots } =
            &self.options;
        let flag = |on: &bool| if *on { "1" } else { "0" };
        crate::fingerprint_parts(&[
            ("max_len", &max_len.to_string()),
            ("tab_len", &tab_len.to_string()),
            ("shorten_comments", flag(shorten_comments)),
            ("reformat_tags", flag(reformat_tags)),
            ("chain_split_dots", flag(chain_split_dots)),
        ])
    }

    fn format(&self, filename: &str, src: &[u8]) -> Result<Vec<u8>, FormatError> {
        native::format(src, &self.options).map_err(|message| FormatError::Message {
            formatter: NAME.to_string(),
            path: filename.to_string(),
            message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_in_the_fingerprint() {
        let base = GolinesOptions::default;
        let all = [
            base(),
            GolinesOptions { max_len: 80, ..base() },
            GolinesOptions { tab_len: 8, ..base() },
            GolinesOptions { shorten_comments: true, ..base() },
            GolinesOptions { reformat_tags: false, ..base() },
            GolinesOptions { chain_split_dots: false, ..base() },
        ];
        let prints: std::collections::HashSet<String> =
            all.iter().map(|o| Golines::new(o.clone()).options_fingerprint()).collect();
        assert_eq!(prints.len(), all.len());
    }
}
