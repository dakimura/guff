// Package imports is documented here; the blank imports are not grouped, so
// go/parser gives none of them a doc comment.
package imports

// why this is here and
// so on.
import _ "os"

import (
	// this one has a doc comment
	_ "net"
	_ "log" // and this one a trailing one
	_ "fmt"
)

import . "io"

// Eof is used so that io is.
var Eof = EOF
