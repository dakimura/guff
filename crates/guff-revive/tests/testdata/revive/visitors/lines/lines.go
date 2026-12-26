//line lines.y:5000

// Package lines has renumbered lines.

package lines

import "errors"

//line lines.y:1000
func loop(s []int) {
	for i, _ := range s {
		_ = i
	}
//line lines.y:2
	for i, _ := range s {
		_ = i
	}
	_ = errors.New("ends.")
}
