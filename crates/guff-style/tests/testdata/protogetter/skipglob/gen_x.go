package skipglob

import "example.com/pb"

// `gen_*{,_pb}.go`: the empty branch.
func f_gen_x(u *pb.User) string {
	return u.Name
}
