package skipglob

import "example.com/pb"

// `cls_[!a].go`.
func f_cls_b(u *pb.User) string {
	return u.Name
}
