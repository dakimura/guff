//go:build go1.26

package embedlitextra

// A go1.26 file in a go1.27 module: FileUsesGoVersion is false, nothing reported.
func old() {
	use(A{B: B{b: 1}})
	t := A{a: 1}
	t.b = 2
}
