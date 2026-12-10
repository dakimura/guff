package extra

import "fmt"

var g string

// The outer object is a package-level variable.
func pkgVarShadow() string {
	g := g + "x"
	for range 2 {
		g += "b"
	}
	return g
}

// The outer object is a universe function.
func universeShadow(x []int) string {
	len := fmt.Sprint(len(x))
	for range 2 {
		len += "b"
	}
	return len
}

// An empty initializer is discarded, even with an outer object around.
func emptyWithOuter(s string) string {
	_ = s
	{
		s := ""
		for range 2 {
			s += "b"
		}
		return s
	}
}

// A non-empty initializer that also mentions the outer object.
func concatEmptyFirst(s string) string {
	{
		var s = "" + s
		for range 2 {
			s += "b"
		}
		return s
	}
}

// Another name: nothing is shadowed.
func otherName(s string) string {
	t := s
	for range 2 {
		t += "b"
	}
	return t
}

// No initializer at all.
func noInit(s string) string {
	_ = s
	{
		var s string
		for range 2 {
			s += "b"
		}
		return s
	}
}

const empty = ""

// An empty named constant initializer.
func emptyNamedConst(s string) string {
	_ = s
	{
		s := empty
		for range 2 {
			s += "b"
		}
		return s
	}
}

// The outer s is mentioned only inside a nested closure's own parameter
// list and body: a different binding.
func closureParam(s string) string {
	{
		s := func(t string) string { return t + "!" }(s)
		for range 2 {
			s += "b"
		}
		return s
	}
}

// No outer object of that name at all.
func noOuter() string {
	u := fmt.Sprint(1)
	for range 2 {
		u += "b"
	}
	return u
}
