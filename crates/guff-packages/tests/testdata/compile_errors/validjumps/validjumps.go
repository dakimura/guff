// Package validjumps has gotos and labels that are valid.
package validjumps

import "fmt"

func back() {
L:
	var x int
	y := 1
	_, _ = x, y
	goto L
}

func overConst() {
	goto L
	const c = 1
	type t int
L:
	fmt.Printf("%s", 1)
}

func beforeGoto() {
	x := 1
	goto L
L:
	_ = x
}

func inner(b bool) {
	goto L
	{
		x := 1
		_ = x
	}
	if y := 1; b {
		_ = y
	}
	for i := 0; i < 1; i++ {
		_ = i
	}
	switch z := 1; z {
	}
L:
}

func outward(b bool) {
	for {
		if b {
			goto L
		}
		x := 1
		_ = x
		break
	}
L:
}

func assign() {
	var x int
	goto L
	x = 1
L:
	_ = x
}

func nested(c chan int, v any) {
Out:
	for {
	Sw:
		switch v.(type) {
		case int:
			break Sw
		case string:
			continue Out
		default:
			break Out
		}
	Sel:
		select {
		case <-c:
			break Sel
		}
	}
	goto E
E:
_:
}
