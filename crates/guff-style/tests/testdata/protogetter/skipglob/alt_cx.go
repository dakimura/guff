package skipglob

import "example.com/pb"

// Kept: neither branch of `alt_{a*,b}x.go` starts with `c`.
func f_alt_cx(u *pb.User) string {
	return u.Name
}
