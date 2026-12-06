package gcren

import s "string\x73"
import t `example.org/bad`

var _ = s.ToUpper
var _ = t.F

func f() int {
	s := 1
	t := 2
	return s + t
}
