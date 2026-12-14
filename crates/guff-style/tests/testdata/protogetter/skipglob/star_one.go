package skipglob

import "example.com/pb"

// `*/skipglob/star_*.go`: only the full path matches (`*` crosses `/`).
func f_star_one(u *pb.User) string {
	return u.Name
}
