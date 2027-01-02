// Package iota holds function literals inside constant declarations. Their
// bodies see the iota of the constant.
package iota

import "fmt"

const (
	_ = iota
	// The array lengths only fit if iota is 1, 2, … in the bodies.
	One   = len([1]func(){func() { var _ [iota]int = [1]int{} }})
	Two   = len([1]func(){func() { var _ [iota]int = [2]int{} }}) + iota - 1
	Three = iota
)

// A nested literal, and one in a parameter type.
const (
	_ = iota
	_ = len([1]func() int{func() int { return func() int { return iota }() }})
	_ = len([1]func([2]int){func(x [iota]int) { _ = x[iota-1] }})
)

// A const group in the body counts for itself, and the outer one goes on.
const (
	_ = iota
	_ = len([1]func(){func() {
		const (
			a = iota
			b
			c
		)
		var _ [c]int = [2]int{}
		var _ [iota]int = [1]int{}
		fmt.Printf("%d %d\n", a, "b")
		_ = b
	}})
	After = iota
)

// The implicit repetition checks the body again, with the next iota.
const (
	Rep0 = len([1]func(){func() { _ = [iota]int{} }})
	Rep1
)

var (
	_ [One]int   = [1]int{}
	_ [Two]int   = [2]int{}
	_ [Three]int = [3]int{}
	_ [After]int = [2]int{}
)

func local() {
	const (
		_ = iota
		n = len([1]func(){func() {
			for i := range iota {
				fmt.Printf("%s\n", i)
			}
		}})
	)
	_ = n
}

var _ = local
