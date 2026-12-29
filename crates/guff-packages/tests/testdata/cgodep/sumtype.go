// Package sumtype declares a sum type, whose variants are looked for among all
// the types of the package, and a C type that is not one.
package sumtype

import "C"

type handle C.int

type char *C.char
