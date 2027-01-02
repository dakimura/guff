// Package api has C in its exported API.
package api

/*
#define LIMIT 7
typedef struct { int n; } pair;
*/
import "C"

// Limit is a C macro.
const Limit = C.LIMIT

// Handle has a C field.
type Handle struct {
	N C.int
	P C.pair
}

// Count is inferred from a C conversion.
var Count = C.int(3)

// New makes a Handle.
func New() (*Handle, error) { return &Handle{}, nil }
