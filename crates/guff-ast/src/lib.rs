// guff: a Rust port of Go's standard library `go/token` package.
//
// Modules:
// * [`token`] — lexical token enum, predicates, precedence.
// * [`position`] — `Pos`, `Position`, `File`, `FileSet` (port of position.go).
// * [`serialize`] — plain-data serialization mirrors of `File`/`FileSet`.
//
// The AVL tree backing `FileSet` lives in a private `tree` module.

pub mod arena;
pub mod ast;
pub mod commentmap;
pub mod constraint;
pub mod directive;
pub mod doc;
pub mod errors;
pub mod filter;
pub mod format;
pub mod gosort;
pub mod import;
pub mod parser;
pub mod parser_interface;
pub mod parser_resolver;
pub mod position;
pub mod print;
pub mod printer;
pub mod resolve;
pub mod rewrite;
pub mod scanner;
pub mod simplify;
pub mod scope;
pub mod serialize;
pub mod stamp;
pub mod tabwriter;
pub mod token;
pub mod walk;

mod tree;

pub use arena::{arena_to_file, file_to_arena, AstArena, AstNode, NodeId, NodeListId};
pub use directive::{parse_directive, Directive, DirectiveArg};
pub use errors::{print_error, Error, ErrorList};
pub use position::{File, FileSet, LineInfo, Pos, Position, NO_POS};
pub use scanner::{ErrorHandler, Mode, Scanner, SCAN_COMMENTS};
pub use scope::{ObjData, ObjDecl, ObjKind, Object, Scope};
pub use serialize::{SerializedFile, SerializedFileSet};
pub use token::*;
