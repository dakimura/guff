package tagalign

// Malformed tags, each reported with structtag.Parse's own error and a fix
// that replaces the tag by itself. Blank lines keep each field single.
type ErrSingle struct {
	A int `json:"a`

	B int `json:`

	C int `:"c"`

	D int `json "d"`

	E int `json:d`

	F int `json:"a\q"`

	// A tab is not a separator to structtag: it ends the key scan.
	H int `json:"h"	xml:"h"`

	// Values are unquoted and printed back with %q.
	I int `json:"\x41" yaml:"i"`

	J int `yaml:"j" json:"é"`

	K int `json:"\xff" yaml:"k"`

	L int `json:"\101\377"`
}

// A malformed tag inside a group is reported and left out of the alignment.
type ErrGroup struct {
	A int    `json:"a" yaml:"a"`
	Bb int   `json:"bb`
	Ccc int  `json:"ccc" yaml:"c"`
	E string `xml:"e" json:"\x41"`
}

// Only one well-formed field is left; it still aligns as a group of one.
type ErrGroupOfOne struct {
	X int `json:x`
	Y int `yaml:"y"`
}

// Every field malformed.
type ErrGroupAll struct {
	X int `json:"x" "`
	Y int `yaml:"y" :`
	Z int `json`
}

// Double-quoted tags.
type DoubleQuoted struct {
	A int    "json:\"a\" yaml:\"a\""
	Bbbb int "json:\"b\""
	C int    "json:\"\\x41\" xml:\"c\""
}

// In a double-quoted tag, `\xff` is a lone byte after the first unquote;
// structtag's second unquote decodes it as U+FFFD (3 bytes wide).
type DoubleQuotedBytes struct {
	A int "json:\"\xff\""

	B int "json:\"\377x\" yaml:\"b\""
}

type DoubleQuotedBytesGroup struct {
	A int "json:\"\xffa\" yaml:\"a\""
	B int `json:"bbbb" yaml:"b"`
	C int `json:"c" yaml:"c"`
}
