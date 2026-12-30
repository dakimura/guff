// Package dep has a constant to inline.
package dep

// Old is New.
//
//go:fix inline
const Old = New

// New is the constant.
const New = 1
