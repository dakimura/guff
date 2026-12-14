package skipglob

import "example.com/pb"

// `gen_*{,_pb}.go`: the `_pb` branch (or `*` = `x_pb`).
func f_gen_x_pb(u *pb.User) string {
	return u.Name
}
