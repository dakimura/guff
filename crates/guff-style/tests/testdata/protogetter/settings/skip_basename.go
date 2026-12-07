package settings

import "example.com/pb"

// skip-files: ["skip_*.go"] matches the base name.
func skipBasename(u *pb.User) string {
	return u.Name
}
