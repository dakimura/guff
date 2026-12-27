package p

import (
	"os"
	"fmt"
)

// A does.
//
// @Param   a  path   int  true  "x  y"  Format(a  (b  c)  d)
// @FAILURE 400  {object}  web.E  "un  closed
// @success  200 [a  [b  c]  (d
// @Paramx  a  b
func param() {}

func inner() {
	// @Summary    s
	_ = 1
}

// A does.
//
// @Summary    s
func two() {}

// B does.
//
// @Summary    s
// @ID    s
func two2() {}

// @Summary   not a doc comment

/* @ID   x */

var  a int // @Param  b   c

//	@ID   日本語   x
//	@Description	y   z
func imp() { fmt.Println() }
