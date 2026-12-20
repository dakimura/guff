// Lined has a package doc that does not start with the package clause.
package lined

//line gen.y:3

// Wrong is the doc of Foo, so start-with-name fires here.
func Foo() {}

// Old is old.
//
// deprecated: use Foo.
func Old() {}

func Undocumented() {}

//line gen.y:400

// Linked mentions [Foo] and has a link definition it never uses.
//
// [unused]: https://example.com
func Linked() {}

// Long has a doc comment line that is far, far longer than the seventy-seven column limit.
func Long() {}

// Stdlib mentions encoding/json.Marshal without a doc link.
func Stdlib() {}

const (
	// Indented is a doc comment inside a group, indented by a tab, and too long for max-len.
	Indented = 1
)
