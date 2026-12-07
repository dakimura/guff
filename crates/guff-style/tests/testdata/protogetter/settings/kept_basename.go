package settings

import "example.com/pb"

// No skip-files pattern matches this name.
func keptBasename(u *pb.User) string {
	return u.Name
}
