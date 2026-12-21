package shapes

//go:genrate echo one
// go:embed x.txt
func B() {}

//go:genrate echo two
func C() {
	s := "//go:genrate in a string"
	r := `
//go:genrate in a raw string
`
	_, _ = s, r // go:noinline trailing
}

/*go:genrate in a block */

//  go:linkname with two spaces
//go:noinline
//go:nosplit 
//go:bogus
