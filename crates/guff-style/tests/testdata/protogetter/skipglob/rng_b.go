package skipglob

import "example.com/pb"

// Kept: `?` needs one character.
func f_rng_b(u *pb.User) string {
	return u.Name
}
