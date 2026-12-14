package skipglob

import "example.com/pb"

// Kept: `upper_*.go` is case-sensitive.
func f_Upper_x(u *pb.User) string {
	return u.Name
}
