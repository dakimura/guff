//! `github.com/dave/dst`'s restorer: positions, lines and comments for a tree
//! that has been decorated.

use std::sync::Arc;

use guff::ast::{Comment, CommentGroup, File};
use guff::{FileSet, Pos};

use super::decorate::{Decoration, Decorations, Space};
use super::visit::{self, Id, Key, Kind, Point, Visitor};

/// Moves the nodes of `file` to where `decorations` wants them. `None` if that
/// has no solution; upstream panics.
pub(super) fn restore(file: &mut File, decorations: &Decorations) -> Option<Arc<FileSet>> {
    let mut r = Restorer {
        decorations,
        nodes: 0,
        cursor: BASE,
        cursor_at_newline: 0,
        lines: vec![0],
        comments: Vec::new(),
    };
    visit::file(&mut r, file);

    // Comments and line breaks may go beyond the last token.
    let mut end = r.cursor;
    for g in &r.comments {
        end = end.max(g.end().0 + 1);
    }
    if let Some(last) = r.lines.iter().max() {
        end = end.max(last + BASE + 1);
    }
    file.comments = r.comments;

    let fset = FileSet::new();
    fset.add_file("", BASE, end - BASE).set_lines(r.lines).then_some(fset)
}

/// The position of the first byte of the first file of a set.
const BASE: i64 = 1;

struct Restorer<'a> {
    decorations: &'a Decorations,
    nodes: usize,
    cursor: i64,
    /// The cursor right after a line break; the next one is then counted
    /// already.
    cursor_at_newline: i64,
    lines: Vec<i64>,
    comments: Vec<CommentGroup>,
}

impl Visitor for Restorer<'_> {
    fn open(&mut self, key: Key, _: Pos) -> Id {
        let id = self.nodes;
        self.nodes += 1;
        self.space(self.decorations.nodes[id].before);
        self.decorate(id, Point::Start, None);
        if key.1 == Kind::File {
            self.cursor += 1;
        }
        id
    }

    fn point(&mut self, id: Id, n: u8) {
        self.decorate(id, Point::Inner(n), None);
    }

    fn token(&mut self, pos: &mut Pos, len: usize) {
        *pos = Pos(self.cursor);
        self.hidden(len);
    }

    fn hidden(&mut self, len: usize) {
        self.cursor += len as i64;
    }

    fn text(&mut self, _: Id, pos: &mut Pos, text: &mut String) {
        if text.starts_with('`') {
            self.lines_of(text);
        }
        self.token(pos, text.len());
    }

    fn close(&mut self, id: Id, comment: Option<&mut Option<CommentGroup>>) {
        self.decorate(id, Point::End, comment);
        self.space(self.decorations.nodes[id].after);
    }
}

impl Restorer<'_> {
    fn line(&mut self, pos: i64) {
        self.lines.push(pos - BASE);
    }

    /// The line breaks in `text`, which starts at the cursor.
    fn lines_of(&mut self, text: &str) {
        for (i, _) in text.match_indices('\n') {
            self.line(self.cursor + i as i64);
        }
    }

    fn space(&mut self, space: Space) {
        let mut newlines = match space {
            Space::None => 0,
            Space::NewLine => 1,
            Space::EmptyLine => 2,
        };
        if self.cursor == self.cursor_at_newline {
            newlines -= 1;
        }
        for _ in 0..newlines {
            // Leave room for a separator, such as a comma.
            self.cursor += 1;
            self.line(self.cursor);
            self.cursor += 1;
            self.cursor_at_newline = self.cursor;
        }
    }

    /// `applyDecorations`. `slot` is where a comment on the last line of the
    /// node goes, if the node has a place for it.
    fn decorate(&mut self, id: Id, point: Point, slot: Option<&mut Option<CommentGroup>>) {
        let mut trailing = None;
        let mut first_line = slot.is_some();
        for &d in self.decorations.points.get(&(id, point)).map_or(&[][..], Vec::as_slice) {
            if point == Point::End && self.cursor_at_newline == self.cursor {
                self.cursor += 1;
            }
            let mut ends_line = true;
            if let Decoration::Comment(c) = d {
                let text = &self.decorations.comments[c];
                ends_line = text.starts_with("//");
                if !ends_line {
                    self.lines_of(text);
                }
                let comment = Comment { slash: Pos(self.cursor), text: text.clone() };
                match trailing {
                    Some(group) if first_line => {
                        let group: &mut CommentGroup = &mut self.comments[group];
                        group.list.push(comment);
                    }
                    _ => {
                        if first_line {
                            trailing = Some(self.comments.len());
                        }
                        self.comments.push(CommentGroup { list: vec![comment] });
                    }
                }
                self.cursor += text.len() as i64;
            }
            if ends_line {
                self.line(self.cursor);
                self.cursor += 1;
                self.cursor_at_newline = self.cursor;
                first_line = false;
            }
        }
        if let Some(slot) = slot {
            *slot = trailing.map(|group| self.comments[group].clone());
        }
    }
}
