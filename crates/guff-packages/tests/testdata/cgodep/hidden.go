// Package hidden declares C types, constants and variables, none of which its
// exported API is made of. `net` and `os/user` are such packages on Linux.
package hidden

/*
#define SIZE 64
typedef struct { int n; } rec;
static int size(int n) { return n; }
*/
import "C"

type (
	_C_int = C.int
	_C_rec = C.rec
)

const _C_SIZE = C.SIZE

var limit = C.size(1)

func _C_n(r *_C_rec) *_C_int { return &r.n }
