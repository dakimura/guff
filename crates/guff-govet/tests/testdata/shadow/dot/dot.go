package dot

import . "example.com/sh/p"

// The shadowed object comes from another package through a dot import: its
// line is p.go's.
func dotImport() {
	if true {
		V := 1
		_ = V
	}
	_ = V
	_ = W
}
