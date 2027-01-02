//! `guff compare --build-tags`: the tags reach both runs.

use std::process::{Command, Output};

fn compare(dir: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_guff"))
        .current_dir(dir)
        .env("GUFF_CACHE", dir.join("cache"))
        .args(["compare", "--no-config"])
        .args(args)
        .output()
        .unwrap()
}

/// golangci-lint is a script here that reports nothing and keeps its
/// arguments, so every finding of guff's run is listed as guff's alone.
#[cfg(unix)]
#[test]
fn build_tags_reach_both_tools() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("go.mod"), "module example.com/m\n\ngo 1.24\n").unwrap();
    fs::write(root.join("a.go"), "package m\n").unwrap();
    for tag in ["one", "two"] {
        let src = format!(
            "//go:build {tag}\n\npackage m\n\nimport \"os\"\n\nfunc {tag}() {{ os.Remove(\"x\") }}\n\nvar _ = {tag}\n"
        );
        fs::write(root.join(format!("{tag}.go")), src).unwrap();
    }
    let fake = root.join("fake-golangci-lint");
    fs::write(
        &fake,
        "#!/bin/sh\n\
         if [ \"$1\" = version ]; then echo 2.16.0; exit 0; fi\n\
         printf '%s\\n' \"$@\" > args.txt\n\
         for a; do case $a in --output.json.path=*) echo '{\"Issues\":[]}' > \"${a#*=}\";; esac; done\n",
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();

    for (tags, forwarded, files) in [
        (&[][..], &[][..], &[][..]),
        (&["--build-tags", "one"], &["--build-tags=one"], &["one.go"]),
        (&["--build-tags=one,two"], &["--build-tags=one,two"], &["one.go", "two.go"]),
        (
            &["--build-tags", "two", "--build-tags", "one"],
            &["--build-tags=two", "--build-tags=one"],
            &["one.go", "two.go"],
        ),
    ] {
        let mut args = vec!["--golangci-lint", fake.to_str().unwrap()];
        args.extend(tags);
        let out = compare(root, &args);
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(i32::from(!files.is_empty())), "{tags:?}: {stdout}{stderr}");
        for file in ["one.go", "two.go"] {
            let listed = stdout.contains(&format!("errcheck  {file}:7:"));
            assert_eq!(listed, files.contains(&file), "{tags:?}: {stdout}");
        }
        let got = fs::read_to_string(root.join("args.txt")).unwrap();
        let got: Vec<&str> = got.lines().filter(|a| a.starts_with("--build-tags")).collect();
        assert_eq!(got, forwarded);
    }
}

/// A value neither tool can read is `compare`'s own usage error.
#[test]
fn a_malformed_build_tags_value_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out = compare(dir.path(), &["--build-tags", "a\"b"]);
    assert_eq!(out.status.code(), Some(3));
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.contains("bare \" in non-quoted-field"), "{stderr}");
}
