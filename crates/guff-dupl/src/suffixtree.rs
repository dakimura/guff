//! Suffix tree for clone detection (port of `suffixtree/suffixtree.go` + `dupl.go`).

use std::collections::BTreeMap;

const INFINITY: i32 = i32::MAX;

/// Position in the token data slice.
pub type Pos = i32;

pub trait Token {
    fn val(&self) -> i32;
}

/// A bare node type (what the dupl engine feeds the tree).
impl Token for i32 {
    fn val(&self) -> i32 {
        *self
    }
}

#[derive(Debug, Clone)]
pub struct SuffixMatch {
    pub ps: Vec<Pos>,
    pub len: Pos,
}

/// Occurrences grouped by the token before each one, keys ascending.
#[derive(Default)]
struct ContextList {
    lists: BTreeMap<i32, Vec<Pos>>,
}

impl ContextList {
    fn add(&mut self, context: i32, pos: Pos) {
        self.lists.entry(context).or_default().push(pos);
    }

    fn get_all(&self) -> Vec<Pos> {
        self.lists.values().flatten().copied().collect()
    }

    fn append(&mut self, other: ContextList) {
        for (context, mut positions) in other.lists {
            self.lists.entry(context).or_default().append(&mut positions);
        }
    }
}

/// A state [`STree::find_dupl_over`] is in the middle of.
struct Frame {
    state: StateId,
    /// Tokens from the root to `state`.
    length: i64,
    /// Next transition of `state` to follow.
    next: usize,
    cl: ContextList,
}

/// Suffix tree over a stream of tokens.
pub struct STree<T: Token> {
    data: Vec<T>,
    root: StateId,
    aux_state: StateId,
    s: StateId,
    start: Pos,
    end: Pos,
    states: Vec<State<T>>,
}

struct State<T: Token> {
    trans: Vec<Tran<T>>,
    link_state: Option<StateId>,
}

type StateId = usize;

struct Tran<T: Token> {
    start: Pos,
    end: Pos,
    state: StateId,
    _marker: std::marker::PhantomData<T>,
}

impl<T: Token + Clone> STree<T> {
    pub fn new() -> Self {
        let mut tree = Self {
            data: Vec::new(),
            root: 0,
            aux_state: 0,
            s: 0,
            start: 0,
            end: 0,
            states: Vec::new(),
        };
        tree.root = tree.new_state();
        tree.aux_state = tree.new_state();
        tree.states[tree.root].link_state = Some(tree.aux_state);
        tree.s = tree.root;
        tree
    }

    fn new_state(&mut self) -> StateId {
        let id = self.states.len();
        self.states.push(State {
            trans: Vec::new(),
            link_state: None,
        });
        id
    }

    /// Append tokens and extend the suffix tree.
    pub fn update(&mut self, tokens: impl IntoIterator<Item = T>) {
        for token in tokens {
            self.data.push(token);
            self.update_one();
            let (s, start) = self.canonize(self.s, self.start, self.end);
            self.s = s;
            self.start = start;
            self.end += 1;
        }
    }

    fn update_one(&mut self) {
        let mut oldr = self.root;
        let mut s = self.s;
        let mut start = self.start;
        let end = self.end;
        let mut r = self.root;

        loop {
            let (nr, end_point) = self.test_and_split(s, start, end - 1);
            r = nr;
            if end_point {
                break;
            }
            self.fork(r, end);
            if oldr != self.root {
                self.states[oldr].link_state = Some(r);
            }
            oldr = r;
            let link = self.states[s].link_state.unwrap_or(self.root);
            let (ns, nstart) = self.canonize(link, start, end - 1);
            s = ns;
            start = nstart;
        }
        if oldr != self.root {
            self.states[oldr].link_state = Some(r);
        }
        self.s = s;
        self.start = start;
    }

    fn test_and_split(&mut self, s: StateId, start: Pos, end: Pos) -> (StateId, bool) {
        let c_val = self.data[self.end as usize].val();
        if start <= end {
            let tr_idx = self.find_tran_idx(s, self.data[start as usize].val());
            let tr = &self.states[s].trans[tr_idx];
            let split_point = tr.start + end - start + 1;
            if self.data[split_point as usize].val() == c_val {
                return (s, true);
            }
            let new_st = self.new_state();
            let (tr_start, tr_end, tr_state) = {
                let tr = &mut self.states[s].trans[tr_idx];
                let ts = tr.start;
                let te = tr.end;
                let st = tr.state;
                tr.end = split_point - 1;
                tr.state = new_st;
                (ts, te, st)
            };
            self.states[new_st].trans.push(Tran {
                start: split_point,
                end: tr_end,
                state: tr_state,
                _marker: std::marker::PhantomData,
            });
            return (new_st, false);
        }
        if s == self.aux_state || self.find_tran(s, c_val).is_some() {
            return (s, true);
        }
        (s, false)
    }

    fn canonize(&self, mut s: StateId, mut start: Pos, end: Pos) -> (StateId, Pos) {
        if s == self.aux_state {
            s = self.root;
            start += 1;
        }
        if start > end || start as usize >= self.data.len() {
            return (s, start);
        }
        loop {
            if start as usize >= self.data.len() {
                break;
            }
            let tr = self
                .find_tran(s, self.data[start as usize].val())
                .expect("transition should exist");
            if tr.end - tr.start > end - start {
                break;
            }
            start += tr.end - tr.start + 1;
            s = tr.state;
            if start > end {
                break;
            }
        }
        (s, start)
    }

    fn fork(&mut self, s: StateId, i: Pos) {
        let r = self.new_state();
        self.states[s].trans.push(Tran {
            start: i,
            end: INFINITY,
            state: r,
            _marker: std::marker::PhantomData,
        });
    }

    fn find_tran_idx(&self, s: StateId, val: i32) -> usize {
        self.states[s]
            .trans
            .iter()
            .position(|t| self.data[t.start as usize].val() == val)
            .expect("transition should exist")
    }

    fn find_tran(&self, s: StateId, val: i32) -> Option<&Tran<T>> {
        self.states[s]
            .trans
            .iter()
            .find(|t| self.data[t.start as usize].val() == val)
    }

    fn tran_len(&self, t: &Tran<T>) -> i64 {
        let act_end = self.tran_act_end(t) as i64;
        act_end - t.start as i64 + 1
    }

    fn tran_act_end(&self, t: &Tran<T>) -> Pos {
        if t.end == INFINITY {
            Pos::from(self.data.len() as i32 - 1)
        } else {
            t.end
        }
    }

    /// Hand `emit` every maximal duplicate at least `threshold` tokens long,
    /// in upstream's order (a state's children before the state).
    ///
    /// Upstream's `walkTrans` is recursive, which Go's growing stacks allow.
    /// The tree is as deep as the longest repeat: a vitess test file with
    /// thousands of identical statements overflowed the worker's stack here, so
    /// the walk keeps its own. Matches are handed over one at a time (upstream
    /// sends them on a channel) because on such a file their position lists
    /// add up to the square of the repeat count.
    pub fn find_dupl_over(&self, threshold: i32, mut emit: impl FnMut(SuffixMatch)) {
        let threshold = i64::from(threshold);
        let mut stack = vec![Frame {
            state: self.root,
            length: 0,
            next: 0,
            cl: ContextList::default(),
        }];
        while let Some(top) = stack.last_mut() {
            if let Some(tr) = self.states[top.state].trans.get(top.next) {
                top.next += 1;
                let length = top.length + self.tran_len(tr);
                if !self.states[tr.state].trans.is_empty() {
                    stack.push(Frame {
                        state: tr.state,
                        length,
                        next: 0,
                        cl: ContextList::default(),
                    });
                } else if length >= threshold {
                    // A leaf: one occurrence, running to the end of the data.
                    let start = i64::from(self.tran_act_end(tr)) + 1 - length;
                    let context = if start > 0 {
                        self.data[start as usize - 1].val()
                    } else {
                        0
                    };
                    top.cl.add(context, start as Pos);
                }
                continue;
            }
            let Some(done) = stack.pop() else { break };
            if done.length < threshold {
                continue;
            }
            if done.cl.lists.len() > 1 {
                // Upstream's order, not position order: `getAll` concatenates
                // the lists by ascending left-context key, each in the order
                // the walk appended to it. `find_syntax_units` judges units on
                // `ps[0]` alone, so which occurrence is first decides what is
                // reported. Sorting by position made grype's longer
                // `affected_package_store_test.go` the first occurrence, whose
                // File node is incomplete, and guff reported its 961-line
                // body; upstream's first occurrence is the shorter
                // `unaffected_…` file, whose File node is one complete unit
                // that the last-unit size check then drops.
                emit(SuffixMatch {
                    ps: done.cl.get_all(),
                    len: done.length as Pos,
                });
            }
            if let Some(parent) = stack.last_mut() {
                parent.cl.append(done.cl);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct CharTok(u8);

    impl Token for CharTok {
        fn val(&self) -> i32 {
            self.0 as i32
        }
    }

    #[test]
    fn construction_cacao() {
        let mut t = STree::new();
        for &b in b"cacao" {
            t.update(std::iter::once(CharTok(b)));
        }
    }

    fn matches(tokens: &[i32], threshold: i32) -> Vec<(Vec<Pos>, Pos)> {
        let mut t = STree::new();
        t.update(tokens.iter().copied());
        let mut out = Vec::new();
        t.find_dupl_over(threshold, |m| out.push((m.ps, m.len)));
        out
    }

    /// Upstream's `TestFindingDupl`, which compares sorted positions.
    #[test]
    fn finds_upstream_test_cases() {
        let line = "All work and no play makes Jack a dull boy";
        let twice = format!("{line}\n{line}$");
        let cases: &[(&str, i32, &[(&[Pos], Pos)])] = &[
            ("abab$", 3, &[]),
            ("abab$", 2, &[(&[0, 2], 2)]),
            ("abcbcabc$", 3, &[(&[0, 5], 3)]),
            ("abcbcabc$", 2, &[(&[0, 5], 3), (&[1, 3, 6], 2)]),
            (&twice, 4, &[(&[0, 43], 42)]),
        ];
        for (text, threshold, want) in cases {
            let tokens: Vec<i32> = text.bytes().map(i32::from).collect();
            let mut got = matches(&tokens, *threshold);
            for (ps, _) in &mut got {
                ps.sort_unstable();
            }
            let want: Vec<(Vec<Pos>, Pos)> =
                want.iter().map(|(ps, len)| (ps.to_vec(), *len)).collect();
            assert_eq!(got, want, "{text:?} at {threshold}");
        }
    }

    /// Upstream's `walkTrans`, recursion and all: the reference for the order
    /// of the matches and of the positions inside each.
    fn walk_recursive(
        tree: &STree<i32>,
        state: StateId,
        end: Pos,
        length: i64,
        threshold: i64,
        out: &mut Vec<(Vec<Pos>, Pos)>,
    ) -> BTreeMap<i32, Vec<Pos>> {
        let mut cl: BTreeMap<i32, Vec<Pos>> = BTreeMap::new();
        if tree.states[state].trans.is_empty() {
            let start = (i64::from(end) + 1 - length) as Pos;
            let context = if start > 0 { tree.data[start as usize - 1] } else { 0 };
            cl.insert(context, vec![start]);
            return cl;
        }
        for tr in &tree.states[state].trans {
            let ln = length + tree.tran_len(tr);
            let child = walk_recursive(tree, tr.state, tree.tran_act_end(tr), ln, threshold, out);
            if ln >= threshold {
                for (context, ps) in child {
                    cl.entry(context).or_default().extend(ps);
                }
            }
        }
        if length >= threshold && cl.len() > 1 {
            out.push((cl.values().flatten().copied().collect(), length as Pos));
        }
        cl
    }

    #[test]
    fn iterative_walk_matches_the_recursive_one() {
        let mut seed = 1u32;
        let mut rand = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % n
        };
        let mut total = 0;
        for round in 0..600 {
            let alphabet = 1 + round % 4;
            let mut tokens: Vec<i32> =
                (0..rand(80)).map(|_| rand(alphabet) as i32).collect();
            tokens.push(-1);
            let threshold = 1 + rand(5) as i32;
            let mut tree = STree::new();
            tree.update(tokens.iter().copied());
            let mut want = Vec::new();
            walk_recursive(&tree, tree.root, 0, 0, i64::from(threshold), &mut want);
            assert_eq!(matches(&tokens, threshold), want, "{tokens:?} at {threshold}");
            total += want.len();
        }
        assert!(total > 1000, "only {total} matches compared");
    }

    /// The tree of `n` equal tokens is `n` states deep.
    #[test]
    fn long_repeats_do_not_overflow_the_stack() {
        let count = std::thread::Builder::new()
            .stack_size(256 << 10)
            .spawn(|| {
                let mut tokens = vec![7; 10_000];
                tokens.push(-1);
                let mut t = STree::new();
                t.update(tokens);
                let mut count = 0;
                t.find_dupl_over(10, |_| count += 1);
                count
            })
            .expect("spawn")
            .join()
            .expect("walk");
        // Every length from 10 to 9999 repeats, at the start of the data
        // (context 0) and after another 7.
        assert_eq!(count, 9_990);
    }
}
