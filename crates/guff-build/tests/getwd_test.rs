//! `guff_build::getwd` is `os.Getwd`: `$PWD` when it names the same directory
//! as `.`, the physical path otherwise. One test, because it moves the
//! process's working directory and environment.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::symlink;

#[test]
fn getwd_prefers_a_pwd_that_names_the_working_directory() {
    let tmp = std::env::temp_dir().join(format!("guff-build-getwd-{}", std::process::id()));
    let real = tmp.join("real");
    fs::create_dir_all(&real).unwrap();
    let link = tmp.join("link");
    let _ = fs::remove_file(&link);
    symlink(&real, &link).unwrap();
    let physical = real.canonicalize().unwrap();

    std::env::set_current_dir(&link).unwrap();
    std::env::set_var("PWD", &link);
    assert_eq!(guff_build::getwd().unwrap(), link);
    assert_eq!(guff_build::abs_path("x/../y".as_ref()).unwrap(), link.join("y"));

    // Stale, relative or unset `$PWD`: the physical directory, as `go list`.
    for pwd in [Some(tmp.join("nonexistent")), Some(tmp.clone()), Some("link".into()), None] {
        match &pwd {
            Some(p) => std::env::set_var("PWD", p),
            None => std::env::remove_var("PWD"),
        }
        assert_eq!(guff_build::getwd().unwrap(), physical, "PWD={pwd:?}");
    }
    std::env::set_current_dir(std::env::temp_dir()).unwrap();
    let _ = fs::remove_dir_all(&tmp);
}
