//! `guff custom` — build a custom guff binary with module plugins.
//!
//! Compatible with golangci-lint's `.custom-gcl.yml` workflow.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Build-config file names (golangci first).
pub const CUSTOM_CONFIG_NAMES: &[&str] = &[".custom-gcl.yml", ".custom-guff.yml"];

/// Parsed `.custom-gcl.yml` / `.custom-guff.yml`.
#[derive(Debug, Clone, Deserialize)]
pub struct CustomGclConfig {
    /// Informational guff version (mismatch → warning only).
    #[serde(default)]
    pub version: Option<String>,
    /// Output binary name (default: `custom-guff`).
    #[serde(default = "default_name")]
    pub name: String,
    /// Directory for the binary (default: `.`).
    #[serde(default = "default_destination")]
    pub destination: String,
    #[serde(default)]
    pub plugins: Vec<CustomPluginEntry>,
}

fn default_name() -> String {
    "custom-guff".into()
}

fn default_destination() -> String {
    ".".into()
}

impl Default for CustomGclConfig {
    fn default() -> Self {
        Self {
            version: None,
            name: default_name(),
            destination: default_destination(),
            plugins: Vec::new(),
        }
    }
}

/// One plugin in `.custom-gcl.yml`.
#[derive(Debug, Clone, Deserialize)]
pub struct CustomPluginEntry {
    /// Module / crate identity (Go module path or crate name).
    pub module: String,
    /// Rust crate to link (defaults to last segment of `module`).
    #[serde(default)]
    pub import: Option<String>,
    /// Local filesystem path to the plugin crate.
    #[serde(default)]
    pub path: Option<String>,
    /// Git tag / version when `path` is absent.
    #[serde(default)]
    pub version: Option<String>,
}

/// Errors from `guff custom`.
#[derive(Debug)]
pub enum CustomError {
    Io(std::io::Error),
    Message(String),
    Cargo(String),
}

impl std::fmt::Display for CustomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Message(m) | Self::Cargo(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for CustomError {}

impl From<std::io::Error> for CustomError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Discover `.custom-gcl.yml` then `.custom-guff.yml` walking up from `start`.
pub fn discover_custom_config(start: &Path) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    loop {
        for name in CUSTOM_CONFIG_NAMES {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Parse a custom-gcl YAML document.
pub fn parse_custom_config(contents: &str) -> Result<CustomGclConfig, CustomError> {
    serde_yaml::from_str(contents).map_err(|e| CustomError::Message(format!("parse config: {e}")))
}

/// Load custom config from a path.
pub fn load_custom_config(path: &Path) -> Result<CustomGclConfig, CustomError> {
    let contents = fs::read_to_string(path)?;
    parse_custom_config(&contents)
}

/// Resolve the guff workspace root (contains `crates/guff-lint`).
pub fn resolve_guff_src() -> Result<PathBuf, CustomError> {
    if let Ok(src) = std::env::var("GUFF_SRC") {
        let p = PathBuf::from(src);
        if p.join("crates/guff-lint").is_dir() {
            return Ok(p);
        }
        return Err(CustomError::Message(format!(
            "GUFF_SRC={} does not look like a guff workspace (missing crates/guff-lint)",
            p.display()
        )));
    }

    // Embedded at compile time of this guff binary (dev / source builds).
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // crates/guff-lint → workspace root
    if let Some(root) = manifest.parent().and_then(|p| p.parent()) {
        if root.join("crates/guff-lint").is_dir() {
            return Ok(root.to_path_buf());
        }
    }

    Err(CustomError::Message(
        "cannot locate guff source: set GUFF_SRC to the workspace root, \
         or run a guff binary built from this repository"
            .into(),
    ))
}

fn cargo_package_name(entry: &CustomPluginEntry) -> String {
    let raw = entry
        .import
        .as_deref()
        .unwrap_or(entry.module.as_str());
    let last = raw.rsplit('/').next().unwrap_or(raw);
    last.replace('_', "-")
}

fn rust_crate_ident(package_name: &str) -> String {
    package_name.replace('-', "_")
}

/// golangci-lint `sanitizeVersion`: keep only letters, digits, `.` and `/`
/// (`strings.FieldsFunc` + `Join`, so everything else is simply dropped).
pub(crate) fn sanitize_version(v: &str) -> String {
    v.chars()
        .filter(|&c| c.is_alphabetic() || c.is_numeric() || c == '.' || c == '/')
        .collect()
}

/// golangci-lint `createVersion`'s format: `<orig>-custom-gcl-<hash>`, both
/// halves sanitized. `hash` is the URL-safe base64 from [`plugins_version_hash`].
pub(crate) fn custom_version(orig: &str, hash: &str) -> String {
    format!(
        "{}-custom-gcl-{}",
        sanitize_version(orig),
        sanitize_version(hash)
    )
}

const B64_STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Padded base64 (Go's `base64.StdEncoding` / `URLEncoding`).
fn base64_padded(data: &[u8], alphabet: &[u8; 64]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(alphabet[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// golangci-lint's `dirFiles` (a modified `dirhash.DirFiles`): every regular
/// file under `dir`, as a `/`-separated path relative to `dir`. Symlinks and
/// other non-regular files are left out (`filepath.Walk` uses `Lstat`).
///
/// Skipped directories: `vendor`, `node_modules` and VCS metadata like
/// upstream, plus `target` — Cargo's build output, the Rust counterpart of
/// `vendor` (hashing it would be slow and change on every local build of the
/// plugin). Upstream also skips nested modules; its check looks for `go.mod`
/// in the *top* directory, which for a Go plugin hashes only the top-level
/// files. guff keeps the evident intent of `dirhash.DirFiles` instead — a
/// subdirectory with its own `go.mod` is another module — because a Rust
/// plugin's code lives in `src/` and the point of the hash is that editing it
/// changes the version.
fn dir_files(dir: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    fn walk(cur: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) -> std::io::Result<()> {
        let mut entries: Vec<_> = fs::read_dir(cur)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)?;
            let child_rel = if rel.is_empty() {
                name.to_string()
            } else {
                format!("{rel}/{name}")
            };
            if meta.is_dir() {
                match name.as_ref() {
                    "vendor" | "node_modules" | "target" | ".bzr" | ".git" | ".hg" | ".svn" => {
                        continue
                    }
                    _ => {}
                }
                if fs::symlink_metadata(path.join("go.mod")).is_ok_and(|m| !m.is_dir()) {
                    continue;
                }
                walk(&path, &child_rel, out)?;
            } else if meta.is_file() {
                out.push((child_rel, path));
            }
        }
        Ok(())
    }
    let meta = fs::metadata(dir)?;
    if !meta.is_dir() {
        return Err(std::io::Error::other(format!(
            "{} is not a directory",
            dir.display()
        )));
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out)?;
    Ok(out)
}

/// `dirhash.Hash1` over [`dir_files`] (golangci-lint `hashDir(path, "",
/// dirhash.DefaultHash)`): `h1:` + base64 of the sha256 of the sorted
/// `"<sha256 hex>  <name>\n"` lines.
pub(crate) fn hash_dir(dir: &Path) -> std::io::Result<String> {
    let mut files = dir_files(dir)?;
    // Byte order, like Go's `sort.Strings`.
    files.sort();
    let mut h = Sha256::new();
    for (file, path) in &files {
        if file.contains('\n') {
            return Err(std::io::Error::other(
                "dirhash: filenames with newlines are not supported",
            ));
        }
        // Read through the real path: a non-UTF-8 name is hashed under its
        // lossy spelling but still read.
        let data = fs::read(path)?;
        let sum = Sha256::digest(&data);
        let hex: String = sum.iter().map(|b| format!("{b:02x}")).collect();
        h.update(format!("{hex}  {file}\n").as_bytes());
    }
    Ok(format!("h1:{}", base64_padded(&h.finalize(), B64_STD)))
}

/// The plugin's `path`, if set. A blank one counts as absent, like
/// golangci-lint's `Configuration.Validate` (`strings.TrimSpace(plugin.Path)`).
fn plugin_path(plugin: &CustomPluginEntry) -> Option<&str> {
    plugin.path.as_deref().filter(|p| !p.trim().is_empty())
}

/// Absolute directory of a `path` plugin (relative paths are resolved
/// against the custom config's directory).
fn plugin_dir(path: &str, config_dir: &Path) -> PathBuf {
    let abs = if Path::new(path).is_absolute() {
        PathBuf::from(path)
    } else {
        config_dir.join(path)
    };
    abs.canonicalize().unwrap_or(abs)
}

/// golangci-lint 2.15 `createVersion`'s hash, before sanitizing: sha256 over
/// the plugins in config order — `module@version` for a versioned plugin,
/// the [`hash_dir`] of the directory for a `path` plugin — as URL-safe base64.
/// (2.14 skipped versioned plugins, so bumping one kept the old version
/// string.)
pub(crate) fn plugins_version_hash(
    plugins: &[CustomPluginEntry],
    config_dir: &Path,
    verbose: bool,
) -> Result<String, CustomError> {
    let mut h = Sha256::new();
    for plugin in plugins {
        match plugin_path(plugin) {
            None => {
                let version = plugin.version.as_deref().unwrap_or("");
                h.update(format!("{}@{}", plugin.module, version).as_bytes());
            }
            Some(path) => {
                let dir = plugin_dir(path, config_dir);
                let dh = hash_dir(&dir).map_err(|e| {
                    CustomError::Message(format!("hash plugin directory: {e}"))
                })?;
                if verbose {
                    eprintln!("guff: {path}: {dh}");
                }
                h.update(dh.as_bytes());
            }
        }
    }
    Ok(base64_padded(&h.finalize(), B64_URL))
}

/// Generate Cargo.toml + src/main.rs for a custom binary (no build).
pub fn generate_custom_project(
    cfg: &CustomGclConfig,
    guff_src: &Path,
    project_dir: &Path,
    config_dir: &Path,
) -> Result<(), CustomError> {
    generate_custom_project_with(cfg, guff_src, project_dir, config_dir, false)
}

fn generate_custom_project_with(
    cfg: &CustomGclConfig,
    guff_src: &Path,
    project_dir: &Path,
    config_dir: &Path,
    verbose: bool,
) -> Result<(), CustomError> {
    if cfg.plugins.is_empty() {
        return Err(CustomError::Message(
            "no plugins listed in custom config".into(),
        ));
    }

    fs::create_dir_all(project_dir.join("src"))?;

    let guff_lint_path = guff_src.join("crates/guff-lint");
    let mut deps = String::new();
    deps.push_str(&format!(
        "guff-lint = {{ path = {:?} }}\n",
        guff_lint_path.display()
    ));
    deps.push_str("mimalloc = \"0.1\"\n");

    let mut force_links = String::new();
    for plugin in &cfg.plugins {
        let pkg = cargo_package_name(plugin);
        let ident = rust_crate_ident(&pkg);
        if let Some(path) = plugin_path(plugin) {
            let abs = plugin_dir(path, config_dir);
            deps.push_str(&format!(
                "{pkg} = {{ path = {:?} }}\n",
                abs.display()
            ));
        } else if let Some(version) = &plugin.version {
            let module = &plugin.module;
            if module.contains('/') || module.starts_with("github.com") {
                let git = if module.starts_with("http") {
                    module.clone()
                } else {
                    format!("https://{module}")
                };
                deps.push_str(&format!(
                    "{pkg} = {{ git = {git:?}, tag = {version:?} }}\n"
                ));
            } else {
                deps.push_str(&format!("{pkg} = {version:?}\n"));
            }
        } else {
            return Err(CustomError::Message(format!(
                "plugin {module}: need `path` or `version`",
                module = plugin.module
            )));
        }
        force_links.push_str(&format!("    let _ = {ident}::FORCE_LINK;\n"));
    }

    let version_hash = plugins_version_hash(&cfg.plugins, config_dir, verbose)?;
    if verbose {
        eprintln!(
            "guff: version: {}",
            custom_version(env!("CARGO_PKG_VERSION"), &version_hash)
        );
    }

    let cargo_toml = format!(
        r#"[package]
name = "{bin_name}"
version = "0.1.0"
edition = "2021"
publish = false

[[bin]]
name = "{bin_name}"
path = "src/main.rs"

[dependencies]
{deps}
"#,
        bin_name = cfg.name,
        deps = deps,
    );
    fs::write(project_dir.join("Cargo.toml"), cargo_toml)?;

    let main_rs = format!(
        r#"//! Generated by `guff custom`. Do not edit.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() -> std::process::ExitCode {{
{force_links}
    guff_lint::set_custom_gcl_hash({hash:?});
    guff_lint::cli::main()
}}
"#,
        force_links = force_links,
        hash = version_hash,
    );
    fs::write(project_dir.join("src/main.rs"), main_rs)?;
    Ok(())
}

/// Options for [`build_custom`].
pub struct BuildCustomOptions {
    pub config: CustomGclConfig,
    /// Directory containing the custom config (for resolving relative plugin paths).
    pub config_dir: PathBuf,
    pub verbose: bool,
    /// Where to place the generated Cargo project (default: temp under destination).
    pub build_dir: Option<PathBuf>,
}

/// Generate, `cargo build --release`, and copy the binary to `destination/name`.
pub fn build_custom(opts: BuildCustomOptions) -> Result<PathBuf, CustomError> {
    let guff_src = resolve_guff_src()?;
    if let Some(ref ver) = opts.config.version {
        let ours = env!("CARGO_PKG_VERSION");
        if ver.trim_start_matches('v') != ours {
            eprintln!(
                "guff: warning: custom config version {ver:?} != guff {ours} (continuing)"
            );
        }
    }

    let dest_dir = PathBuf::from(&opts.config.destination);
    fs::create_dir_all(&dest_dir)?;

    let project_dir = match &opts.build_dir {
        Some(p) => p.clone(),
        None => dest_dir.join(".guff-custom-build"),
    };
    if project_dir.exists() {
        fs::remove_dir_all(&project_dir)?;
    }
    fs::create_dir_all(&project_dir)?;

    generate_custom_project_with(
        &opts.config,
        &guff_src,
        &project_dir,
        &opts.config_dir,
        opts.verbose,
    )?;

    if opts.verbose {
        eprintln!("guff: building custom binary in {}", project_dir.display());
    }

    let mut cmd = Command::new("cargo");
    cmd.arg("build")
        .arg("--release")
        .arg("--manifest-path")
        .arg(project_dir.join("Cargo.toml"));
    if !opts.verbose {
        cmd.arg("--quiet");
    }
    let status = cmd.status()?;
    if !status.success() {
        return Err(CustomError::Cargo(format!(
            "cargo build failed with status {status}"
        )));
    }

    let built = project_dir
        .join("target/release")
        .join(&opts.config.name);
    #[cfg(windows)]
    let built = built.with_extension("exe");

    if !built.is_file() {
        return Err(CustomError::Message(format!(
            "expected binary at {} after cargo build",
            built.display()
        )));
    }

    let out = dest_dir.join(&opts.config.name);
    fs::copy(&built, &out)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&out)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&out, perms)?;
    }

    if opts.verbose {
        eprintln!("guff: wrote {}", out.display());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_golangci_shaped_config() {
        let yaml = r#"
version: "0.1.0"
name: custom-guff
destination: .
plugins:
  - module: guff-plugin-example
    path: ./crates/guff-plugin-example
  - module: github.com/acme/lints
    import: github.com/acme/lints/foo
    version: v1.2.3
"#;
        let cfg = parse_custom_config(yaml).unwrap();
        assert_eq!(cfg.name, "custom-guff");
        assert_eq!(cfg.plugins.len(), 2);
        assert_eq!(cfg.plugins[0].module, "guff-plugin-example");
        assert_eq!(
            cfg.plugins[1].import.as_deref(),
            Some("github.com/acme/lints/foo")
        );
    }

    #[test]
    fn package_name_from_import() {
        let e = CustomPluginEntry {
            module: "github.com/acme/lints".into(),
            import: Some("github.com/acme/lints/foo".into()),
            path: None,
            version: Some("v1".into()),
        };
        assert_eq!(cargo_package_name(&e), "foo");
        assert_eq!(rust_crate_ident("guff-plugin-example"), "guff_plugin_example");
    }

    #[test]
    fn generate_project_smoke() {
        let dir = tempfile::tempdir().unwrap();
        let guff_src = resolve_guff_src().expect("guff src available in tests");
        let cfg = CustomGclConfig {
            version: Some("0.1.0".into()),
            name: "custom-guff".into(),
            destination: ".".into(),
            plugins: vec![CustomPluginEntry {
                module: "guff-plugin-example".into(),
                import: None,
                path: Some(
                    guff_src
                        .join("crates/guff-plugin-example")
                        .to_string_lossy()
                        .into(),
                ),
                version: None,
            }],
        };
        let project = dir.path().join("proj");
        generate_custom_project(&cfg, &guff_src, &project, dir.path()).unwrap();
        let toml = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(toml.contains("guff-plugin-example"));
        assert!(toml.contains("guff-lint"));
        let main = fs::read_to_string(project.join("src/main.rs")).unwrap();
        assert!(main.contains("guff_lint::cli::main"));
        assert!(main.contains("guff_plugin_example"));
        let hash = plugins_version_hash(&cfg.plugins, dir.path(), false).unwrap();
        assert!(main.contains(&format!("guff_lint::set_custom_gcl_hash({hash:?});")));
        // The version is set before the CLI runs.
        assert!(main.find("set_custom_gcl_hash").unwrap() < main.find("cli::main").unwrap());
    }

    // Expected values below come from golangci-lint 2.15.0's own code run with
    // go1.27.1: `dirhash.HashDir(dir, "", dirhash.DefaultHash)`, and
    // `createVersion` (sha256 of the plugin entries, `base64.URLEncoding`,
    // `sanitizeVersion`).

    fn write(root: &Path, rel: &str, data: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    fn sample_plugin(root: &Path) {
        write(root, "a.txt", "hello\n");
        write(root, "src/lib.rs", "fn x() {}\n");
        write(root, "Cargo.toml", "[package]\nname = \"p\"\n");
    }

    const SAMPLE_DIRHASH: &str = "h1:EcIEIeE4avqhtWotwhmpFO446QGIlNgtO0vkkAtHKkk=";

    fn path_plugin(path: &str) -> CustomPluginEntry {
        CustomPluginEntry {
            module: "example.com/p".into(),
            import: None,
            path: Some(path.into()),
            version: None,
        }
    }

    fn versioned_plugin(version: &str) -> CustomPluginEntry {
        CustomPluginEntry {
            module: "github.com/acme/lints".into(),
            import: None,
            path: None,
            version: Some(version.into()),
        }
    }

    #[test]
    fn sanitize_version_like_golangci() {
        // builder_test.go Test_sanitizeVersion.
        for (input, want) in [
            (" te&st", "test"),
            (" te|st", "test"),
            ("v1.2.3", "v1.2.3"),
            ("feat/test", "feat/test"),
            ("value --key", "valuekey"),
            ("cd8b1177", "cd8b1177"),
        ] {
            assert_eq!(sanitize_version(input), want, "{input:?}");
        }
    }

    #[test]
    fn base64_matches_go_encodings() {
        for (data, std, url) in [
            (&b""[..], "", ""),
            (&b"f"[..], "Zg==", "Zg=="),
            (&b"fo"[..], "Zm8=", "Zm8="),
            (&b"foo"[..], "Zm9v", "Zm9v"),
            (&[0xfb, 0xff, 0xbf][..], "+/+/", "-_-_"),
        ] {
            assert_eq!(base64_padded(data, B64_STD), std);
            assert_eq!(base64_padded(data, B64_URL), url);
        }
    }

    #[test]
    fn hash_dir_is_dirhash_h1() {
        let dir = tempfile::tempdir().unwrap();
        sample_plugin(dir.path());
        assert_eq!(hash_dir(dir.path()).unwrap(), SAMPLE_DIRHASH);
    }

    #[test]
    fn hash_dir_skips_build_vcs_and_nested_modules() {
        let dir = tempfile::tempdir().unwrap();
        sample_plugin(dir.path());
        write(dir.path(), "target/release/x", "binary");
        write(dir.path(), ".git/HEAD", "ref: refs/heads/main\n");
        write(dir.path(), "vendor/v.go", "package v\n");
        write(dir.path(), "node_modules/m.js", "1\n");
        write(dir.path(), "sub/go.mod", "module sub\n");
        write(dir.path(), "sub/s.go", "package s\n");
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.path().join("a.txt"), dir.path().join("link")).unwrap();
        assert_eq!(hash_dir(dir.path()).unwrap(), SAMPLE_DIRHASH);
    }

    #[test]
    fn hash_dir_changes_with_content_and_names() {
        let dir = tempfile::tempdir().unwrap();
        sample_plugin(dir.path());
        write(dir.path(), "src/lib.rs", "fn y() {}\n");
        let edited = hash_dir(dir.path()).unwrap();
        assert_ne!(edited, SAMPLE_DIRHASH);

        let dir2 = tempfile::tempdir().unwrap();
        sample_plugin(dir2.path());
        fs::rename(dir2.path().join("a.txt"), dir2.path().join("b.txt")).unwrap();
        assert_ne!(hash_dir(dir2.path()).unwrap(), SAMPLE_DIRHASH);

        let dir3 = tempfile::tempdir().unwrap();
        sample_plugin(dir3.path());
        write(dir3.path(), "src/new.rs", "");
        assert_ne!(hash_dir(dir3.path()).unwrap(), SAMPLE_DIRHASH);
    }

    #[test]
    fn hash_dir_rejects_a_file() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "f", "x");
        assert!(hash_dir(&dir.path().join("f")).is_err());
        assert!(hash_dir(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn version_hash_matches_create_version() {
        let dir = tempfile::tempdir().unwrap();
        sample_plugin(&dir.path().join("plug"));
        // `module@version` only (2.14 hashed nothing here).
        assert_eq!(
            plugins_version_hash(&[versioned_plugin("v1.2.3")], dir.path(), false).unwrap(),
            "2r_atVoArb29g8T2Mr23QPL9Z0dF8LVQPUohxup8oyg="
        );
        // Mixed, in config order; the relative path is resolved against the
        // config directory, and the absolute path is not part of the hash.
        let mixed = [versioned_plugin("v1.2.3"), path_plugin("plug")];
        let hash = plugins_version_hash(&mixed, dir.path(), false).unwrap();
        assert_eq!(hash, "vCuVB1jjVKtbYnFjnGf9nPrNCi2KL-RoMStr_SWQ6V8=");
        assert_eq!(
            custom_version("0.1.0", &hash),
            "0.1.0-custom-gcl-vCuVB1jjVKtbYnFjnGf9nPrNCi2KLRoMStrSWQ6V8"
        );
        let abs = dir.path().join("plug").to_string_lossy().into_owned();
        let other = tempfile::tempdir().unwrap();
        assert_eq!(
            plugins_version_hash(&[versioned_plugin("v1.2.3"), path_plugin(&abs)], other.path(), false)
                .unwrap(),
            hash
        );
    }

    #[test]
    fn blank_path_counts_as_absent() {
        let dir = tempfile::tempdir().unwrap();
        let mut blank = versioned_plugin("v1.2.3");
        blank.path = Some("  ".into());
        assert_eq!(
            plugins_version_hash(&[blank.clone()], dir.path(), false).unwrap(),
            plugins_version_hash(&[versioned_plugin("v1.2.3")], dir.path(), false).unwrap()
        );
        let guff_src = resolve_guff_src().expect("guff src available in tests");
        let cfg = CustomGclConfig {
            plugins: vec![blank],
            ..CustomGclConfig::default()
        };
        let project = dir.path().join("proj");
        generate_custom_project(&cfg, &guff_src, &project, dir.path()).unwrap();
        let toml = fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(toml.contains("lints = { git = \"https://github.com/acme/lints\", tag = \"v1.2.3\" }"), "{toml}");
    }

    #[test]
    fn version_hash_changes_with_version_source_and_order() {
        let dir = tempfile::tempdir().unwrap();
        sample_plugin(&dir.path().join("plug"));
        let base = [versioned_plugin("v1.2.3"), path_plugin("plug")];
        let h = |plugins: &[CustomPluginEntry]| {
            plugins_version_hash(plugins, dir.path(), false).unwrap()
        };
        let before = h(&base);
        assert_eq!(h(&base), before, "deterministic");
        assert_ne!(h(&[versioned_plugin("v1.2.4"), path_plugin("plug")]), before);
        assert_ne!(h(&[path_plugin("plug"), versioned_plugin("v1.2.3")]), before);
        write(&dir.path().join("plug"), "src/lib.rs", "fn changed() {}\n");
        assert_ne!(h(&base), before);
        let err = plugins_version_hash(&[path_plugin("missing")], dir.path(), false).unwrap_err();
        assert!(err.to_string().starts_with("hash plugin directory: "), "{err}");
    }
}
