package skipglob

import "example.com/pb"

// `gen_*{,_pb}.go`: `*` matches the empty string, then the empty branch (v0.2.3 did not match).
func f_gen_(u *pb.User) string {
	return u.Name
}
