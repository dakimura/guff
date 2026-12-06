// Package assignrhs pins two places where errorlint's allowlist reads the AST
// literally (go-errorlint v1.9.0, allowed.go / lint.go):
//
//   - assigningCallExprs keys on `NodeParent[ident]` being an *ast.AssignStmt,
//     which also holds for an identifier directly on the right-hand side. Its
//     "assigning expression" is Rhs[0] unless the lists have the same length
//     and an LHS identifier has the same name.
//   - A callee is matched with `call.Fun.(*ast.SelectorExpr)` and no unparen,
//     both for the allowlist and for fmt.Errorf.
package assignrhs

import (
	"bytes"
	"errors"
	"fmt"
	"io"
)

// Keeps the tree building after --fix rewrites comparisons to errors.Is.
var _ = errors.Is

var r = bytes.NewReader(nil)

func g() int { return 0 }

func h() error { return nil }

// 1: err on the RHS, Rhs[0] is a call that is not a selector: reported.
func rhsFirstCall() bool {
	_, err := r.ReadByte()
	n, e := g(), err
	_, _ = n, e
	return err == io.EOF
}

// 2: err on the RHS at index 0: same object, skipped.
func rhsFirstSelf() bool {
	_, err := r.ReadByte()
	e, n := err, g()
	_, _ = n, e
	return err == io.EOF
}

// 3: plain copy: skipped.
func rhsCopy() bool {
	_, err := r.ReadByte()
	e := err
	_ = e
	return err == io.EOF
}

// 4: err on the RHS, Rhs[0] is another identifier that traces back to an
// allowed call: allowed.
func rhsFirstIdent() bool {
	_, err := r.ReadByte()
	_, other := r.ReadByte()
	a, b := other, err
	_, _ = a, b
	return err == io.EOF
}

// 5: Rhs[0] is an identifier assigned from a non-allowed call: reported.
func rhsFirstIdentBad() bool {
	_, err := r.ReadByte()
	other := h()
	a, b := other, err
	_, _ = a, b
	return err == io.EOF
}

// 6: parenthesized callee: not a selector, reported.
func parenCallee() bool {
	_, err := (r.ReadByte)()
	return err == io.EOF
}

// 7: parenthesized call on the RHS: neither a call nor an identifier, reported.
func parenCall() bool {
	_, err := (r.ReadByte())
	return err == io.EOF
}

// 8: `=` with err on the RHS; Rhs[0] is a conversion (callee not a selector): reported.
func rhsAssignSel() bool {
	_, err := r.ReadByte()
	var e error
	var n byte
	n, e = byte(r.Size()), err
	_, _ = n, e
	return err == io.EOF
}

// 9: parenthesized fmt.Errorf: not recognized, so no non-wrapping finding.
func parenErrorf(err error) error {
	return (fmt.Errorf)("wrap: %v", err)
}

// 10: plain fmt.Errorf for contrast: reported.
func plainErrorf(err error) error {
	return fmt.Errorf("wrap: %v", err)
}
