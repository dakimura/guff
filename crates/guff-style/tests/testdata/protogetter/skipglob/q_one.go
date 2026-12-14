package skipglob

import "example.com/pb"

// `*skipglob?q_one.go`: `?` matches the `/` of the full path.
func f_q_one(u *pb.User) string {
	return u.Name
}
