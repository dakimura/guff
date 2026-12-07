// shapes is a package doc that starts lowercase. second sentence lowercase
package shapes

// lower is a declaration. it has a lowercase second sentence. and a third
func lower() {}

// Upper is fine. Every sentence starts with a capital.
func Upper() {}

// éclair starts with a multibyte letter. é is lowercase. ok
func éclair() {}

// Multi says ü. ünicode follows a multibyte rune. wrap
func Multi() {}

// Abbrev uses e.g. lowercase after an abbreviation, i.e. this one
func Abbrev() {}

// Paren (ends in a paren.) then lowercase follows
func Paren() {}

// Exclaim! lower after bang? lower after question
func Exclaim() {}

/* Block is one line. lower in a block */
func Block() {}

/*
Block2 spans lines. lower on a later line
  indented code line
and lower again
*/
func Block2() {}

// Tagged ends with a tag line.
//
//nolint:all
func Tagged() {}

// URL ends with a link https://example.com/path
func URL() {}

// Code ends with an indented example:
//
//	x := 1
func Code() {}

// Colon ends with a colon:
func Colon() {}

// ---
func Dashes() {}

// Japanese ends with a full stop。
func Japanese() {}

// Parenthesised (ends inside.)
func Parenthesised() {}

// Trailing spaces end here   
func Trailing() {}

/* Inline block before code */ func InlineBlock() {}

// Multi-line with a blank in the middle
//
// and a lowercase start and no period
func Blank() {}

var (
	// grouped is inside a var block. lowercase here
	grouped = 1

	// Grouped2 has a period.
	grouped2 = 2

	/* blockInGroup is a block comment in a group */
	blockInGroup = 3
)

const single = 1 // inline on a const

// Excluded line matches the exclude pattern TODO
func Excluded() {}

// Exclude only the last line.
// TODO handle this
func ExcludedLast() {}

// The fix for a period on the first line of two. lower
// next line ends fine.
func TwoLines() {}

// ǆemo starts with a titlecase-able digraph. ǆ lower
func Digraph() {}

// Ordinal ª is Lo not Ll. ª then
func Ordinal() {}

// Modifier ʰ is Lm. ʰ then
func Modifier() {}

func body() {
	// body comment without period. lower
	x := 1 // inline comment in body. lower
	_ = x
/* column one in body */
// column one line comment in body
	/*
	   multi-line block in body
	*/
}

// top level free comment. lower

/* top level free block. lower */

type T struct {
	// field comment. lower
	F int // inline field. lower
}
