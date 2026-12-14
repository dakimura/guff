package skipglob

import "example.com/pb"

// `alt_{a*,b}x.go`: the `a*` branch spans the `aa` before `x` (v0.2.3 did not match).
func f_alt_aaax(u *pb.User) string {
	return u.Name
}
