package settings

import "example.com/pb"

// skip-files: ["{brace,curly}s.go"] matches this base name.
func braces(u *pb.User) string {
	return u.Name
}
