package skipglob

import "example.com/pb"

// `gen_*{,_pb}.go` with `*` = `x.pb.go.txt`: `*` crosses dots.
func f_gen_x_pb_go_txt(u *pb.User) string {
	return u.Name
}
