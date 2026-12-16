//! Windows application manifest for the `guff` binary.
//!
//! Two settings matter for a linter that walks module caches and prints
//! diagnostics:
//!
//! - `longPathAware`: Go module cache paths routinely exceed the legacy
//!   260-character `MAX_PATH`; without the manifest opt-in, file reads
//!   under deep cache paths fail on Windows even though `go` itself (which
//!   prefixes `\\?\` internally) reads them fine.
//! - UTF-8 active code page: diagnostics carry source excerpts and
//!   non-ASCII messages; the UTF-8 code page keeps them intact on
//!   consoles and in redirected output.
//!
//! On macOS the binary links CoreFoundation and CoreServices only for
//! `--watch` (notify's FSEvents backend). Loading and initializing the two
//! frameworks costs about 0.75ms on every launch, so they are marked
//! delay-initialized when the linker supports it (see
//! `delay_init_watch_frameworks`). On Apple silicon the binary is also
//! linked with chained fixups (see `chained_fixups`). Other targets: no-op.

use embed_manifest::manifest::{ActiveCodePage, Setting};
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(
            new_manifest("guff")
                .long_path_aware(Setting::Enabled)
                .active_code_page(ActiveCodePage::Utf8),
        )
        .expect("unable to embed Windows manifest");
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        delay_init_watch_frameworks();
        if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
            chained_fixups();
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}

/// Links the arm64 macOS binary with chained fixups (PERF V9-85).
///
/// rustc's aarch64-apple-darwin target sets the minimum OS to 11.0, and
/// Apple's linker only switches to chained fixups by default from 12.0, so
/// the binary otherwise carries classic rebase/bind opcodes
/// (`LC_DYLD_INFO_ONLY`). dyld then walks every pointer in the 670KB of
/// `__DATA_CONST` before `main` and dirties each page it touches. With
/// `LC_DYLD_CHAINED_FIXUPS` the fixups are applied per page as pages are
/// first used: about 3.5M fewer instructions, 84 fewer pages and 0.12ms
/// less wall on every launch.
///
/// Only aarch64: every arm64 Mac runs macOS 11 or later, whose dyld reads
/// chained fixups. The x86_64 target's minimum OS is 10.12, whose dyld does
/// not, and the linker accepts `-fixup_chains` there without complaint, so
/// it would produce a binary that cannot launch on those systems.
///
/// The probe is the same as `delay_init_watch_frameworks`: link a trivial
/// program with the flag using the default `cc`, and leave the flag off when
/// it fails (an old linker) or a custom linker is configured.
fn chained_fixups() {
    if std::env::var_os("RUSTC_LINKER").is_some() {
        return;
    }
    let ok = probe_link(
        "fixup_probe",
        &["-arch", "arm64", "-mmacosx-version-min=11.0", "-Wl,-fixup_chains"],
    );
    if ok {
        println!("cargo:rustc-link-arg-bins=-Wl,-fixup_chains");
    }
}

/// Links `int main(void) { return 0; }` with the default `cc` and `args`;
/// true when the link succeeds. `name` keeps the probes' files apart in
/// `OUT_DIR`.
fn probe_link(name: &str, args: &[&str]) -> bool {
    let Some(out) = std::env::var_os("OUT_DIR") else {
        return false;
    };
    let out = std::path::PathBuf::from(out);
    let src = out.join(format!("{name}.c"));
    if std::fs::write(&src, "int main(void) { return 0; }\n").is_err() {
        return false;
    }
    std::process::Command::new("cc")
        .arg(&src)
        .arg("-o")
        .arg(out.join(name))
        .args(args)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Marks CoreFoundation and CoreServices delay-initialized (PERF V9-84).
///
/// Only the `--watch` FSEvents watcher (fsevent-sys, via notify) uses them,
/// yet dyld otherwise runs their initializers before `main` on every
/// launch: about 11.5M instructions and 0.75ms wall, which is 2–5% of a
/// cached `guff run`. With `-delay_framework` dyld defers the initializers
/// until the first call into the framework; the load command stays, so a
/// dyld that does not know the flag loads them eagerly as before.
///
/// Older Apple linkers do not accept the flag, so it is added only when a
/// probe link with it succeeds. The probe runs the default `cc`; when a
/// custom linker is configured (`RUSTC_LINKER`, e.g. lld or a zig wrapper)
/// it would not test the linker that actually runs, so the flag is left
/// off. The env vars that pick the toolchain re-run the probe when they
/// change, so a cached result never outlives a linker switch.
fn delay_init_watch_frameworks() {
    for var in ["RUSTC_LINKER", "CC", "DEVELOPER_DIR", "SDKROOT"] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    if std::env::var_os("RUSTC_LINKER").is_some() {
        return;
    }
    let ok = probe_link(
        "delay_probe",
        &[
            "-framework",
            "CoreFoundation",
            "-framework",
            "CoreServices",
            "-Wl,-delay_framework,CoreFoundation",
            "-Wl,-delay_framework,CoreServices",
        ],
    );
    if ok {
        println!("cargo:rustc-link-arg-bins=-Wl,-delay_framework,CoreFoundation");
        println!("cargo:rustc-link-arg-bins=-Wl,-delay_framework,CoreServices");
    }
}
