package skipglob

import "example.com/pb"

// `**super_x.go`: `**` on the base name.
func f_super_x(u *pb.User) string {
	return u.Name
}
