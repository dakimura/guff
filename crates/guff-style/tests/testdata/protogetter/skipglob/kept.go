package skipglob

import "example.com/pb"

// Kept: no pattern matches.
func f_kept(u *pb.User) string {
	return u.Name
}
