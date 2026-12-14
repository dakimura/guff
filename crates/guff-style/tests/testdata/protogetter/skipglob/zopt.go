package skipglob

import "example.com/pb"

// Kept: `{zz/,}opt.go` needs `opt.go` or `zz/opt.go`.
func f_zopt(u *pb.User) string {
	return u.Name
}
