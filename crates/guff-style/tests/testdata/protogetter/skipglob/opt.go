package skipglob

import "example.com/pb"

// `{zz/,}opt.go`: only the empty branch matches, via the base name.
func f_opt(u *pb.User) string {
	return u.Name
}
