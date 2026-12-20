package lined

/*
int one(void) { return 1; }
*/
import "C"

// Wrong is the doc of One, in a cgo file.
func One() int { return int(C.one()) }

func BareC() {}

// Retired is retired.
//
// deprecated: use One.
func Retired() {}

// LongC has a doc comment line that is far, far longer than the seventy-seven column limit.
func LongC() {}

// StdC mentions encoding/json.Marshal without a doc link.
func StdC() {}

// LinkedC has a link definition it never uses.
//
// [nowhere]: https://example.com
func LinkedC() {}
