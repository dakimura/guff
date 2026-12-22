// Package dep supplies the imported halves of the fixture: function-valued
// variables, interfaces and an alias, all reached through a package selector.
package dep

// Hook is a variable, so `dep.Hook()` calls no declared function.
var Hook = func() error { return nil }

// Hooks has a function-valued field that shares a name with a method the
// std-error-handling preset excludes by message.
type Hooks struct {
	Close func() error
	Run   func(int) (int, error)
}

// Registry is a package variable whose field holds the function.
var Registry Hooks

// Declared is an ordinary function.
func Declared() error { return nil }

// Closer, Middle and Outer form a chain of embedded interfaces.
type Closer interface{ Close() error }

// Middle embeds Closer.
type Middle interface{ Closer }

// Outer embeds Middle and defines Sync itself.
type Outer interface {
	Middle
	Sync() error
}

// Other has the same method as Closer and is unrelated to it.
type Other interface{ Close() error }

// Shut is an alias of an interface.
type Shut = Closer

// NewOuter returns an Outer.
func NewOuter() Outer { return nil }
