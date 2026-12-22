// Package box declares a new-like function and methods of the same name that are
// not.
package box

// Ptr is new-like.
func Ptr(v int) *int { return &v }

type Box struct{}

// Ptr copies first.
func (Box) Ptr(v int) *int {
	w := v
	return &w
}

type Ptrer interface{ Ptr(v int) *int }
