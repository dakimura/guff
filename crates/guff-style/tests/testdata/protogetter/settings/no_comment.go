package settings

import "example.com/pb"

func noComment(u *pb.User) string {
	return u.Name
}
