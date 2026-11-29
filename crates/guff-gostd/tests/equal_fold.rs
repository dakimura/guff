//! Replays `testdata/equal_fold.tsv` — `strings.EqualFold` as answered by the
//! Go that built the pinned golangci-lint (`compat/oracles/regen.sh gofold`) —
//! against `guff_gostd::unicode::equal_fold`, and walks every fold orbit of the
//! generated `unicode.SimpleFold` table.

use guff_gostd::unicode::{equal_fold, simple_fold};

const GROUND_TRUTH: &str = include_str!("testdata/equal_fold.tsv");

fn unhex(s: &str) -> String {
    let bytes: Vec<u8> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect();
    String::from_utf8(bytes).expect("corpus rows are valid UTF-8")
}

#[test]
fn equal_fold_matches_go_on_every_row() {
    let mut rows = 0;
    let mut bad = Vec::new();
    for line in GROUND_TRUTH.lines() {
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 5, "malformed row: {line:?}");
        let (a, b) = (unhex(cols[2]), unhex(cols[3]));
        let want = match cols[4] {
            "true" => true,
            "false" => false,
            other => panic!("bad verdict {other:?} in {line:?}"),
        };
        rows += 1;
        // EqualFold is symmetric; ask both ways so the swap is exercised.
        for (x, y) in [(&a, &b), (&b, &a)] {
            if equal_fold(x, y) != want {
                bad.push(format!("{}\t{}\twant {want}", cols[0], cols[1]));
            }
        }
    }
    assert!(rows > 3000, "corpus shrank to {rows} rows");
    assert!(bad.is_empty(), "{} disagreements:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn simple_fold_orbits_close() {
    // Every rune the table moves comes back to itself, and every member of
    // its orbit is fold-equal to it.
    for r in 0..=0x10_FFFF_i32 {
        let Some(c) = char::from_u32(r as u32) else { continue };
        let mut f = simple_fold(r);
        let mut steps = 0;
        while f != r {
            let fc = char::from_u32(f as u32).expect("fold of a scalar is a scalar");
            assert!(equal_fold(&c.to_string(), &fc.to_string()), "{c:?} {fc:?}");
            f = simple_fold(f);
            steps += 1;
            assert!(steps < 8, "orbit of {r:#x} does not close");
        }
    }
    assert_eq!(simple_fold(-1), -1);
    assert_eq!(simple_fold(0x11_0000), 0x11_0000);
}
