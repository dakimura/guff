//! Structural expression helpers for govet checks.

use guff::ast::{Expr, ParenExpr};
use guff::token::Token;

pub fn unparen<'a>(e: &'a Expr) -> &'a Expr {
    let mut cur = e;
    while let Expr::ParenExpr(ParenExpr { x, .. }) = cur {
        cur = x;
    }
    cur
}

pub fn token_is_shift(op: Token) -> bool {
    matches!(op, Token::SHL | Token::SHR)
}

pub fn token_is_shift_assign(op: Option<Token>) -> bool {
    matches!(op, Some(Token::ShlAssign) | Some(Token::ShrAssign))
}
