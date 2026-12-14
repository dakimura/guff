package skipglob

import "example.com/pb"

// `rng_[a-c]?.go`.
func f_rng_bz(u *pb.User) string {
	return u.Name
}
