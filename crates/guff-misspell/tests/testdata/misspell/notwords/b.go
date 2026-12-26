package a

import "strings"

// The comment decides which lines are checked with mode: restricted, and then
// the code of the line is checked as well.

var recieve = 1

var (
	langauge = "seperate" // clean comment
	_        = "seperate" // recieve
	_        = "seperate" // see https://example.com/recieve
	_        = "seperate" // xrecieve
	_        = "seperate" // reCieve
	_        = "seperate" // normalise
	_        = "seperate" // amercia
)

var _ = /* recieve */ "seperate" /* clean */ + "langauge"

/* recieve
clean */
var _ = "seperate"

/* clean
recieve */ var _ = "seperate"

/* clean
seperate
clean */ var _ = "seperate"

// Comment markers inside literals.
var (
	_ = "// recieve"
	_ = "/* recieve"
	_ = '"' + len("seperate") // recieve
	_ = '\'' + len("seperate") // clean
	_ = "\"// recieve"
	_ = "\\" // recieve
	_ = `// recieve
/* recieve`
	_ = strings.ToLower("*/ seperate") // recieve
)
