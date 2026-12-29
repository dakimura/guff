// Copyright 2026 日本　Ünïcode a{,2} \<b\> [&&].

// Package m is a fixture.
package m

import (
	"fmt"
	"net/http"
	"os"
	"strings"

	"example.com/m/p2"
)

var 日本 = 1                    // full　width
var éa = 2                    // tail é
var abc = 3                   // a{,2} b
var K1 = 4                    // \<b\>
var ſs = 5                    // [&&] x--y
var x٣ = 6                    // 日本 語
var a_b9 = 7                  // a.b*c+d
var password日 = "aeiou12#$%^" // k
var passwd = "aeiou12#$%^"

func calls(f http.File) error {
	p2.Abcf(3)
	p2.Été(4)
	p2.Kel(5)
	p2.F٣(6)
	_ = p2.F_3(7)
	p2.Logſ(8)
	fmt.Println(9)
	_ = http.StatusText(10)
	_ = strings.Repeat("a", 11)
	mathé(12)
	math(13)
	xs := []any{1, 2}
	p2.Abcf(xs)
	p2.Été(xs)
	p2.F٣(xs)
	p2.Errabc = nil
	p2.Err日本 = nil
	p2.Erré1 = nil
	p2.ErrK = nil
	p2.Err_9 = nil
	return p2.Été()
}

func math(int)  {}
func mathé(int) {}

func strs() []string {
	a := []string{"日本語", "日本語", "日本語", "éa1", "éa1", "éa1", "abcd", "abcd", "abcd"}
	b := []string{"x　y", "x　y", "x　y", "a b", "a b", "a b", "K12", "K12", "K12"}
	c := []string{"a{,2}", "a{,2}", "a{,2}", "\\<b", "\\<b", "\\<b", "x٣x", "x٣x", "x٣x"}
	return append(append(a, b...), c...)
}

func structs() {
	_ = p2.Étoile{A: 1}
	_ = p2.Abc{A: 1}
	_ = p2.A9{A: 1}
	_ = p2.Aſ{A: 1}
}

func enums(c p2.Color, u p2.É色) {
	switch c {
	case p2.Red:
	}
	switch u {
	case p2.U:
	}
}

func Ret1() p2.Iface  { return nil }
func Ret2() p2.Iface色 { return nil }

func wraps(i p2.Iface, j p2.Iface色) error {
	if i != nil {
		return i.Do()
	}
	if j != nil {
		return j.Do()
	}
	_, err := os.Open("x")
	if err != nil {
		return err
	}
	return p2.Abcf()
}

const (
	q1 = "SELECT * FROM 表"
	q2 = "SELECT * FROM users　x"
	q3 = "SELECT * FROM t9"
)

// first comment ends 日本
func c1() {}

// tab é here
func c2() {}

// plain a{,2} here
func c3() {}

// \<b\> here
func c4() {}
