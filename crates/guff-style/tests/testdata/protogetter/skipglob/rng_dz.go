package skipglob

import "example.com/pb"

// Kept: `d` is outside `[a-c]`.
func f_rng_dz(u *pb.User) string {
	return u.Name
}
