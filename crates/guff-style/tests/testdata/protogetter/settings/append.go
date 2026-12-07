package settings

import "example.com/pb"

// The first argument of append is filtered unless replace-first-arg-in-append
// is set; later arguments are reported either way.
func appends(u *pb.User, v *pb.User) {
	u.Names = append(u.Names, "x")
	_ = append(v.Names, u.Name)
	_ = append(u.Names, v.Names...)
	_ = append([]string{}, u.Name, v.Name)
	_ = append(u.GetNames(), v.Name)
	var ptrs []*string
	_ = append(ptrs, u.Nickname)
	_ = append((u.Names), "y")
}
