package main

import (
	"example.com/lists/named"
	"fmt"
	"os"
)

func order() {}

const first = 1

var second = 2

type third int

func use(string) {}

func calls() {
	use("in a call")
	use("in a call")
	use("in a call")
}

func returns1() string { return "returned" }
func returns2() string { return "returned" }
func returns3() string { return "returned" }

func assigns() {
	a := "assigned"
	b := "assigned"
	c := "assigned"
	use(a + b + c)
}

var han = "漢字"
var hangul = "한국어"
var hiragana = "ひらがな"

func shadow(len int) int { return len }

type declares struct{}

func (declares) copy() {}

func main() { fmt.Println(os.Args, named.N) }
