package skipglob

import "example.com/pb"

// `alt_{a*,b}x.go`: the `b` branch.
func f_alt_bx(u *pb.User) string {
	return u.Name
}
