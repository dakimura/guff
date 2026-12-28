//! `github.com/dave/dst`'s decorator: which node each comment and line break
//! of a file belongs to.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use guff::ast::{CommentGroup, File};
use guff::{File as SourceFile, FileSet, Pos};

use super::annotation;
use super::visit::{self, Id, Key, Kind, Point, Visitor};

/// The line breaks before or after a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Space {
    #[default]
    None,
    NewLine,
    EmptyLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Decoration {
    NewLine,
    /// An index into [`Decorations::comments`].
    Comment(usize),
}

/// What the restorer needs besides the tree. A node is known by its number in
/// the order of the walk.
#[derive(Default)]
pub(super) struct Decorations {
    pub nodes: Vec<Node>,
    pub points: HashMap<(Id, Point), Vec<Decoration>>,
    pub comments: Vec<String>,
    ids: HashMap<Key, Id>,
}

pub(super) struct Node {
    kind: Kind,
    pub before: Space,
    pub after: Space,
    start_indent: i64,
    end_indent: i64,
}

impl Decorations {
    /// Takes the comments out of `file`, which was parsed from `src` into
    /// `fset` without errors.
    pub fn of(fset: &FileSet, file: &mut File, src: &str) -> Self {
        let groups = std::mem::take(&mut file.comments);
        let source = fset.file(file.package).expect("the file was parsed into this set");
        let mut d = Decorator {
            out: Decorations::default(),
            fragments: Vec::with_capacity(src.len() / 2),
            cursor: 0,
            imports: Vec::new(),
        };
        visit::file(&mut d, file);
        d.add_comments_and_newlines(&source, groups, src);
        d.fragments.sort_by_key(|f| f.pos);
        d.indents(&source);
        d.attach_comments();
        d.attach_newlines();
        d.out
    }

    pub fn id(&self, key: Key) -> Id {
        self.ids[&key]
    }

    pub fn node(&mut self, key: Key) -> &mut Node {
        let id = self.id(key);
        &mut self.nodes[id]
    }

    pub fn at(&self, key: Key, point: Point) -> &[Decoration] {
        self.points.get(&(self.id(key), point)).map_or(&[], Vec::as_slice)
    }

    /// Whether golines has marked the line that starts (or ends) with a node.
    pub fn is_annotated(&self, key: Key, point: Point) -> bool {
        matches!(self.at(key, point).last(), Some(&Decoration::Comment(c))
            if annotation::is(&self.comments[c]))
    }
}

#[derive(Debug, Clone, Copy)]
enum What {
    Point(Id, Point),
    Token,
    /// A raw string: the lines it goes over are none of ours.
    Raw(usize),
    Comment { index: usize, indent: i64 },
    NewLine { empty: bool },
}

#[derive(Debug, Clone, Copy)]
struct Fragment {
    pos: i64,
    what: What,
    /// The point that a comment or a line break was given to.
    attached: Option<(Id, Point)>,
}

struct Decorator {
    out: Decorations,
    fragments: Vec<Fragment>,
    cursor: i64,
    /// The fragments of each import spec.
    imports: Vec<Range<usize>>,
}

impl Visitor for Decorator {
    fn open(&mut self, key: Key, pos: Pos) -> Id {
        let id = self.out.nodes.len();
        self.out.nodes.push(Node {
            kind: key.1,
            before: Space::None,
            after: Space::None,
            start_indent: 0,
            end_indent: 0,
        });
        let previous = self.out.ids.insert(key, id);
        debug_assert!(previous.is_none(), "two nodes at {key:?}");
        if pos.is_valid() {
            self.cursor = pos.0;
        }
        if key.1 == Kind::Import {
            self.imports.push(self.fragments.len()..0);
        }
        self.push(What::Point(id, Point::Start));
        id
    }

    fn point(&mut self, id: Id, n: u8) {
        self.push(What::Point(id, Point::Inner(n)));
    }

    fn token(&mut self, pos: &mut Pos, len: usize) {
        if pos.is_valid() {
            self.cursor = pos.0;
        }
        self.hidden(len);
    }

    fn hidden(&mut self, len: usize) {
        self.push(What::Token);
        self.cursor += len as i64;
    }

    fn text(&mut self, _: Id, pos: &mut Pos, text: &mut String) {
        if pos.is_valid() {
            self.cursor = pos.0;
        }
        self.push(if text.starts_with('`') { What::Raw(text.len()) } else { What::Token });
        self.cursor += text.len() as i64;
    }

    fn close(&mut self, id: Id, _: Option<&mut Option<CommentGroup>>) {
        self.push(What::Point(id, Point::End));
        if self.out.nodes[id].kind == Kind::Import {
            self.imports.last_mut().expect("opened").end = self.fragments.len();
        }
    }

    fn imports(&mut self) {
        for range in std::mem::take(&mut self.imports) {
            self.fragments.extend_from_within(range);
        }
    }
}

impl Decorator {
    fn push(&mut self, what: What) {
        self.fragments.push(Fragment { pos: self.cursor, what, attached: None });
    }

    fn add_comments_and_newlines(
        &mut self,
        source: &SourceFile,
        groups: Vec<CommentGroup>,
        src: &str,
    ) {
        // The lines that start inside of a comment or a literal.
        let mut avoid = HashSet::new();
        let line = |pos: i64| source.line(Pos(pos));
        let mut inside = |start: i64, len: usize| {
            let (from, to) = (line(start), line(start + len as i64));
            avoid.extend(from + 1..=to);
        };
        for f in &self.fragments {
            if let What::Raw(len) = f.what {
                inside(f.pos, len);
            }
        }
        for c in groups.into_iter().flat_map(|g| g.list) {
            if c.text.starts_with("/*") {
                inside(c.slash.0, c.text.len());
            }
            let index = self.out.comments.len();
            self.fragments.push(Fragment {
                pos: c.slash.0,
                what: What::Comment { index, indent: 0 },
                attached: None,
            });
            self.out.comments.push(c.text);
        }

        // Upstream asks for the line of every byte and looks for changes. They
        // are where a line starts, and with a `//line` directive anywhere.
        let base = source.base();
        let max = base + source.size();
        let candidates: Vec<i64> = if src.contains("//line ") || src.contains("/*line ") {
            (base..max).collect()
        } else {
            source.lines().into_iter().map(|l| base + l).collect()
        };
        let mut current = 1;
        let mut skip = 0;
        for i in candidates {
            if i < skip || i >= max {
                continue;
            }
            let at = line(i);
            if at == current {
                continue;
            }
            current = at;
            if avoid.contains(&current) {
                continue;
            }
            let next = if i < max - 1 { line(i + 1) } else { current };
            let empty = next != current;
            self.fragments.push(Fragment {
                pos: i - 1,
                what: What::NewLine { empty },
                attached: None,
            });
            if empty {
                current = next;
                skip = i + 2;
            }
        }
    }

    /// How far the line of each comment, and of the start and the end of each
    /// node, is indented.
    fn indents(&mut self, source: &SourceFile) {
        let column = |pos: i64| {
            let known = source.base() <= pos && pos <= source.base() + source.size();
            if known { source.position(Pos(pos)).column } else { 0 }
        };
        let mut current = 0;
        let mut after_newline = true;
        for f in &mut self.fragments {
            if after_newline {
                current = column(f.pos);
            }
            after_newline = false;
            match &mut f.what {
                What::Point(id, Point::Start) => self.out.nodes[*id].start_indent = current,
                What::Point(id, Point::End) => self.out.nodes[*id].end_indent = current,
                What::Comment { index, indent } => {
                    *indent = current;
                    after_newline = self.out.comments[*index].starts_with("//");
                }
                What::NewLine { .. } => after_newline = true,
                What::Point(..) | What::Token | What::Raw(_) => {}
            }
        }
    }

    /// The first pass of upstream's `link`.
    fn attach_comments(&mut self) {
        for i in 0..self.fragments.len() {
            match self.fragments[i].what {
                What::Point(id, Point::End) => self.attach_hanging(i, id),
                What::Comment { .. } if self.fragments[i].attached.is_none() => {
                    let (swept, point) = [
                        // On the same line, before the comment.
                        (true, true, false),
                        // After it, up to an empty line.
                        (false, true, true),
                        // Before it, back to an empty line.
                        (false, true, false),
                        // The same, over empty lines.
                        (false, false, true),
                        (false, false, false),
                    ]
                    .into_iter()
                    .find_map(|(newline, empty, forward)| {
                        self.find_point(newline, empty, i, forward)
                    })
                    .expect("there is a point between any two tokens");
                    self.attach(&swept, point);
                }
                _ => {}
            }
        }
    }

    /// The comments below the last statement of a block or clause belong to
    /// it if they are indented like it, although what follows is nearer.
    fn attach_hanging(&mut self, i: usize, id: Id) {
        let node = &self.out.nodes[id];
        // Not for a labeled statement.
        if !matches!(node.kind, Kind::Stmt | Kind::Block | Kind::Clause | Kind::Decl) {
            return;
        }
        let (start, mut end) = (node.start_indent, node.end_indent);
        if start == end && node.kind == Kind::Clause {
            // An empty clause ends where it starts.
            end += 1;
        }
        if end != start + 1 {
            return;
        }
        let (mut here, there, next) = self.find_indented_comments(i + 1, end, start);
        if let Some(&last) = here.last() {
            if matches!(self.fragments[last].what, What::NewLine { .. }) {
                // It separates the two groups, and is attached as spacing.
                here.pop();
            }
            self.attach(&here, (id, Point::End));
        }
        if let (false, Some(point)) = (there.is_empty(), next) {
            let next = &self.out.nodes[point.0];
            let wanted = matches!(
                next.kind,
                Kind::Stmt | Kind::Block | Kind::Clause | Kind::Labeled | Kind::Decl
            );
            if wanted && next.start_indent == start {
                self.attach(&there, point);
            }
        }
    }

    /// `findIndentedComments`: the fragments with comments of the first indent,
    /// those with comments of the second, and the point that follows them.
    fn find_indented_comments(
        &self,
        from: usize,
        first: i64,
        second: i64,
    ) -> (Vec<usize>, Vec<usize>, Option<(Id, Point)>) {
        let mut found = [Vec::new(), Vec::new()];
        let mut stage = 0;
        let mut past_newline = false;
        let mut next = None;
        for i in from..self.fragments.len() {
            match self.fragments[i].what {
                What::Point(id, point) => {
                    next = Some((id, point));
                    break;
                }
                What::NewLine { .. } => past_newline = true,
                What::Comment { indent, .. } if past_newline => {
                    if stage == 0 && indent != first && indent == second {
                        stage = 1;
                    } else if indent != [first, second][stage] {
                        break;
                    }
                }
                What::Comment { .. } => {}
                What::Token | What::Raw(_) => break,
            }
            found[stage].push(i);
        }
        let [here, there] = found;
        (here, there, next)
    }

    /// `findDecoration`: the nearest point in a direction, and the fragments
    /// on the way there, in the order of the file.
    fn find_point(
        &self,
        stop_at_newline: bool,
        stop_at_empty_line: bool,
        from: usize,
        forward: bool,
    ) -> Option<(Vec<usize>, (Id, Point))> {
        let mut swept = Vec::new();
        let mut i = from;
        loop {
            let f = self.fragments.get(i)?;
            match f.what {
                What::Point(id, point) => {
                    if !forward {
                        swept.reverse();
                    }
                    return Some((swept, (id, point)));
                }
                What::NewLine { empty } if stop_at_newline || stop_at_empty_line && empty => {
                    return None;
                }
                What::NewLine { .. } | What::Comment { .. } => {
                    if f.attached.is_none() {
                        swept.push(i);
                    }
                }
                What::Token | What::Raw(_) => return None,
            }
            i = if forward { i + 1 } else { i.checked_sub(1)? };
        }
    }

    fn attach(&mut self, fragments: &[usize], point: (Id, Point)) {
        for &i in fragments {
            match self.fragments[i].what {
                What::Comment { index, .. } => {
                    self.out.points.entry(point).or_default().push(Decoration::Comment(index));
                }
                What::NewLine { empty } => self.append_newline(point, empty),
                What::Point(..) | What::Token | What::Raw(_) => continue,
            }
            self.fragments[i].attached = Some(point);
        }
    }

    fn append_newline(&mut self, point: (Id, Point), empty: bool) {
        let decorations = self.out.points.entry(point).or_default();
        let mut n = if empty { 2 } else { 1 };
        if let Some(&Decoration::Comment(c)) = decorations.last() {
            // A line comment ends its line itself.
            n -= usize::from(self.out.comments[c].starts_with("//"));
        }
        decorations.extend(std::iter::repeat_n(Decoration::NewLine, n));
    }

    /// The second pass of `link`.
    fn attach_newlines(&mut self) {
        for i in 0..self.fragments.len() {
            let Fragment { what: What::NewLine { empty }, attached: None, .. } = self.fragments[i]
            else {
                continue;
            };
            let next = self.find_node(i, true);
            let previous = self.find_node(i, false);
            let space = if empty { Space::EmptyLine } else { Space::NewLine };
            if let Some(id) = next {
                let before = &mut self.out.nodes[id].before;
                *before = space.max(*before);
            }
            if let Some(id) = previous {
                let after = &mut self.out.nodes[id].after;
                *after = space.max(*after);
            }
            if next.is_none() && previous.is_none() {
                let (_, point) = self
                    .find_point(false, false, i, false)
                    .or_else(|| self.find_point(false, false, i, true))
                    .expect("there is a point between any two tokens");
                self.append_newline(point, empty);
            }
        }
    }

    /// The node that starts after a line break, or ends before it.
    fn find_node(&self, from: usize, forward: bool) -> Option<Id> {
        let wanted = if forward { Point::Start } else { Point::End };
        let mut i = from;
        loop {
            let f = self.fragments.get(i)?;
            match f.what {
                What::Point(id, point) => return (point == wanted).then_some(id),
                What::Comment { .. } | What::NewLine { .. } => {
                    if let Some((id, _)) = f.attached.filter(|&(_, point)| point == wanted) {
                        return Some(id);
                    }
                }
                What::Token | What::Raw(_) => return None,
            }
            i = if forward { i + 1 } else { i.checked_sub(1)? };
        }
    }
}
