package swaggo

// Blanks in brackets and quotes stay, closed or not.

// A does.
//
// @Param   a  path   int  true  "x  y"  Format(a  (b  c)  d)
// @FAILURE 400  {object}  web.E  "un  closed
// @success  200 [a  [b  c]  (d
// @Paramx  a  b
func param() {}
