package globdir

import "example.com/pb"

// skip-files: ["**/globdir/*.go"] matches the full path (gobwas/glob without
// separators: `*` crosses `/`).
func globDir(u *pb.User) string {
	return u.Name
}
