package importescape

// Import paths are string literals, and Go decodes their escapes
// (go/types: validatedImportPath -> strconv.Unquote). Every spelling below
// imports a real package; the type checker must resolve each one, or every
// type-aware finding on a call through it disappears.

import (
	s "\x73trings"     // \x escape, renamed
	"stri\156gs"       // octal escape
	u "\u0073trings"   // \u escape, renamed
	"\x73\x6fr\x74"    // only escapes in the first letters
	r `strings`        // raw literal
	"\U00000073trconv" // \U escape
)

func HexRenamed(x string) string {
	i := s.Index(x, "=")
	if i >= 0 {
		return x[:i]
	}
	return ""
}

func Octal(x string) string {
	i := strings.Index(x, ":")
	if i >= 0 {
		return x[i+1:]
	}
	return ""
}

func UnicodeRenamed(x string) string {
	j := u.IndexByte(x, '=')
	if j >= 0 {
		return x[:j]
	}
	return ""
}

func Raw(x string) string {
	k := r.Index(x, ";")
	if k >= 0 {
		return x[:k]
	}
	return ""
}

func Sort(xs []int) { sort.Ints(xs) }

func Conv(n int) string { return strconv.Itoa(n) }
