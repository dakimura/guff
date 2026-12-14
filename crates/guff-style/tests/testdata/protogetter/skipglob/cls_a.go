package skipglob

import "example.com/pb"

// Kept: `cls_[!a].go` excludes `a`.
func f_cls_a(u *pb.User) string {
	return u.Name
}
