//! Port of `stringVal` in go/constant/value.go: a string constant whose
//! concatenations are lazy.
//!
//! Original Go source:
//!   Copyright 2013 The Go Authors. All rights reserved.
//!   Use of this source code is governed by a BSD-style license.
//!
//! The type checker keeps the value of every subexpression, so the constant
//! `"a" + "b" + … ` with n terms is n values. Building each one eagerly is
//! quadratic in the source: 8,000 terms of 400 bytes held 12.9 GB. As in Go
//! (golang.org/issue/23348), a sum refers to its operands until somebody asks
//! for its bytes.

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Sums up to this many bytes are built at once. A [`Sum`] node is larger than
/// that, so for a short string laziness would only cost memory.
const EAGER_LEN: usize = 64;

/// The bytes of a [`crate::Value::String`]. Cloning is cheap.
///
/// [`len`](Self::len) and [`is_empty`](Self::is_empty) never build the string;
/// [`as_bytes`](Self::as_bytes) does, once. There is deliberately no `Deref`
/// to `[u8]`, which would hide that difference.
#[derive(Clone)]
pub struct StringVal(Repr);

#[derive(Clone)]
enum Repr {
    Flat(Arc<[u8]>),
    Sum(Arc<Sum>),
}

/// `l + r`, longer than [`EAGER_LEN`].
struct Sum {
    len: usize,
    /// The concatenation, once somebody asked for it.
    flat: OnceLock<Box<[u8]>>,
    /// The operands. `None` only after `flat` was set (or during drop).
    parts: Mutex<Option<(StringVal, StringVal)>>,
}

impl StringVal {
    /// Length in bytes (Go's `stringVal.len`).
    pub fn len(&self) -> usize {
        match &self.0 {
            Repr::Flat(b) => b.len(),
            Repr::Sum(s) => s.len,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes, building them on the first call (Go's `stringVal.string`).
    pub fn as_bytes(&self) -> &[u8] {
        match &self.0 {
            Repr::Flat(b) => b,
            Repr::Sum(s) => {
                let flat = s.flat.get_or_init(|| s.join());
                // Like Go, let go of the operands: they are not needed again.
                // Take them out first so they are dropped without the lock.
                let parts = s.lock().take();
                drop(parts);
                flat
            }
        }
    }

    /// `self + other`.
    pub(crate) fn concat(self, other: StringVal) -> StringVal {
        if other.is_empty() {
            return self;
        }
        if self.is_empty() {
            return other;
        }
        let len = self.len().saturating_add(other.len());
        if len <= EAGER_LEN {
            let mut b = Vec::with_capacity(len);
            b.extend_from_slice(self.as_bytes());
            b.extend_from_slice(other.as_bytes());
            return b.into();
        }
        StringVal(Repr::Sum(Arc::new(Sum {
            len,
            flat: OnceLock::new(),
            parts: Mutex::new(Some((self, other))),
        })))
    }
}

impl Sum {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(StringVal, StringVal)>> {
        // Nothing panics while holding the lock.
        self.parts.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Concatenate the leaves. Go loops down the left side and recurses into
    /// the right; an explicit stack handles a chain that is deep on either.
    fn join(&self) -> Box<[u8]> {
        let mut out = Vec::with_capacity(self.len);
        let mut todo = Vec::new();
        push_parts(self, &mut todo, &mut out);
        while let Some(v) = todo.pop() {
            match &v.0 {
                Repr::Flat(b) => out.extend_from_slice(b),
                Repr::Sum(s) => push_parts(s, &mut todo, &mut out),
            }
        }
        debug_assert_eq!(out.len(), self.len);
        out.into_boxed_slice()
    }
}

/// Append `s` to `out` if it is built, else push its operands, left on top.
fn push_parts(s: &Sum, todo: &mut Vec<StringVal>, out: &mut Vec<u8>) {
    if let Some(b) = s.flat.get() {
        out.extend_from_slice(b);
        return;
    }
    let parts = s.lock().clone();
    match parts {
        Some((l, r)) => {
            todo.push(r);
            todo.push(l);
        }
        // Another thread built it since the check above.
        None => out.extend_from_slice(s.flat.get().expect("operands are dropped after `flat` is set")),
    }
}

/// The derived drop would recurse once per term of a chain.
impl Drop for Sum {
    fn drop(&mut self) {
        let mut todo = Vec::new();
        let mut take = |s: &mut Sum, todo: &mut Vec<StringVal>| {
            if let Some((l, r)) = s.parts.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
                todo.push(l);
                todo.push(r);
            }
        };
        take(self, &mut todo);
        while let Some(v) = todo.pop() {
            if let Repr::Sum(s) = v.0 {
                // `into_inner` rather than `try_unwrap`: of several threads
                // dropping the last references, exactly one gets the node.
                if let Some(mut s) = Arc::into_inner(s) {
                    take(&mut s, &mut todo);
                }
            }
        }
    }
}

impl From<Vec<u8>> for StringVal {
    fn from(b: Vec<u8>) -> Self {
        StringVal(Repr::Flat(b.into()))
    }
}

/// Prints the bytes as a list, like the `Vec<u8>` it stands for.
impl fmt::Debug for StringVal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_bytes().fmt(f)
    }
}

/// Serialized as the plain byte sequence.
impl Serialize for StringVal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.as_bytes().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StringVal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<u8>::deserialize(deserializer).map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(b: &[u8]) -> StringVal {
        b.to_vec().into()
    }

    fn is_lazy(v: &StringVal) -> bool {
        matches!(&v.0, Repr::Sum(s) if s.flat.get().is_none())
    }

    #[test]
    fn short_sums_are_flat_and_long_ones_lazy() {
        let short = leaf(&[b'a'; 32]).concat(leaf(&[b'b'; 32]));
        assert!(matches!(short.0, Repr::Flat(_)));
        let long = short.clone().concat(leaf(b"c"));
        assert!(is_lazy(&long));
        assert_eq!(long.len(), 65);
        assert!(is_lazy(&long), "len must not build the string");
        assert_eq!(long.as_bytes(), [&[b'a'; 32][..], &[b'b'; 32], b"c"].concat());
        assert!(!is_lazy(&long));
        let Repr::Sum(s) = &long.0 else { unreachable!() };
        assert!(s.lock().is_none(), "the operands are released");
    }

    #[test]
    fn an_empty_operand_adds_no_node() {
        let long = leaf(&[b'a'; 100]);
        assert!(matches!(long.clone().concat(leaf(b"")).0, Repr::Flat(_)));
        assert!(matches!(leaf(b"").concat(long).0, Repr::Flat(_)));
    }

    /// Left-deep, right-deep and mixed chains, with some inner nodes already
    /// built, against plain concatenation; bytes that are not UTF-8 included.
    #[test]
    fn chains_join_in_order() {
        for shape in 0..3 {
            let (mut v, mut want) = (leaf(b""), Vec::new());
            for i in 0..2_000usize {
                let t = [i as u8, 0xff, (i >> 8) as u8];
                if shape == 0 || (shape == 2 && i % 3 != 0) {
                    v = v.concat(leaf(&t));
                    want.extend_from_slice(&t);
                } else {
                    v = leaf(&t).concat(v);
                    want.splice(0..0, t);
                }
                if i % 700 == 699 {
                    assert_eq!(v.as_bytes(), want, "shape {shape}, term {i}");
                }
            }
            assert_eq!(v.len(), want.len());
            assert_eq!(v.as_bytes(), want, "shape {shape}");
        }
    }

    #[test]
    fn a_shared_operand_is_used_twice() {
        let mut v = leaf(&[b'a'; 40]).concat(leaf(&[b'b'; 40]));
        for _ in 0..4 {
            v = v.clone().concat(v);
        }
        assert_eq!(v.as_bytes(), [[b'a'; 40], [b'b'; 40]].concat().repeat(16));
    }

    /// Neither building nor dropping may recurse per term.
    #[test]
    fn deep_chains_fit_a_small_stack() {
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(|| {
                for left in [true, false] {
                    for build in [true, false] {
                        let mut v = leaf(&[b'x'; 80]);
                        for _ in 0..100_000 {
                            let t = leaf(b"yz");
                            v = if left { v.concat(t) } else { t.concat(v) };
                        }
                        if build {
                            assert_eq!(v.as_bytes().len(), 200_080);
                        }
                        drop(v);
                    }
                }
            })
            .expect("spawn")
            .join()
            .expect("the chain overflowed the stack");
    }

    /// Threads that build overlapping nodes at the same time agree.
    #[test]
    fn concurrent_builds_agree() {
        for _ in 0..50 {
            let mut nodes = vec![leaf(&[b'x'; 80])];
            for i in 0..200u8 {
                nodes.push(nodes.last().unwrap().clone().concat(leaf(&[i])));
            }
            let nodes = &nodes;
            std::thread::scope(|s| {
                for t in 0..4 {
                    s.spawn(move || {
                        for i in 0..nodes.len() {
                            let i = if t % 2 == 0 { i } else { nodes.len() - 1 - i };
                            let b = nodes[i].as_bytes();
                            assert_eq!(b.len(), 80 + i);
                            assert!(b[80..].iter().enumerate().all(|(k, &c)| c == k as u8));
                        }
                    });
                }
            });
        }
    }

    #[test]
    fn debug_is_the_byte_list() {
        let v = leaf(&[1; 60]).concat(leaf(&[2; 60]));
        assert_eq!(format!("{v:?}"), format!("{:?}", v.as_bytes().to_vec()));
    }
}
