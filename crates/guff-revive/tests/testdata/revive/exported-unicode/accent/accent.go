// Package été has a name outside ASCII.
package été

// ÉtéX starts with the package name.
type ÉtéX int

// ÉTÉ_y starts with the package name.
const ÉTÉ_y = 1

// Étéx is another word.
var Étéx int

// Eteaux is too different.
func Eteaux() {}

// Abcd日 has the length of the package name inside its last letter.
func Abcd日() {}

// élan is almost documented.
func Élan() {}

// ÉLAN is almost documented.
func Élan2() {}

// ÉLAN3 is almost documented.
func Élan3() {}

// ça is almost documented.
type Ça struct{}

// Another comment.
type Çb struct{}

func Ñandu() {}

var first, Second = 1, 2

const (
	One, two, Three = 1, 2, 3
	four, Été       = 4, 5
)

// Both are documented together.
var Both, Together int
