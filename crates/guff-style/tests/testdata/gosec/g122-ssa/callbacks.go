// Package callbacks is gosec's G122 seen from the walk: which function values
// `ResolveFuncs` can reach from the callback argument. It follows a function, a
// closure, a phi, a type change and a `*` load, and nothing else.
//
// Every callback's sink is on a line of its own, so the expected set says which
// callbacks were found.
package callbacks

import (
	"io/fs"
	"os"
	"path/filepath"
)

// A literal held by a local, in every way of declaring one.
func Define(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	return filepath.WalkDir(root, cb)
}

func VarInit(root string) error {
	var cb = func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	return filepath.WalkDir(root, cb)
}

func VarTyped(root string) error {
	var cb fs.WalkDirFunc = func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	return filepath.WalkDir(root, cb)
}

func VarThenAssign(root string) error {
	var cb filepath.WalkFunc
	cb = func(path string, info os.FileInfo, err error) error {
		return os.Remove(path) // fires
	}
	return filepath.Walk(root, cb)
}

func Tuple(root string) error {
	n, cb := 1, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	_ = n
	return filepath.WalkDir(root, cb)
}

func Alias(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	other := cb
	return filepath.WalkDir(root, other)
}

func Converted(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	return filepath.WalkDir(root, fs.WalkDirFunc(cb))
}

func ConvertedInline(root string) error {
	return filepath.WalkDir(root, fs.WalkDirFunc(func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}))
}

func Parens(root string) error {
	return filepath.WalkDir(root, (func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}))
}

// A closure over the caller's variables is a MakeClosure, not a bare function.
func Capturing(root string, dry bool) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		if dry {
			return nil
		}
		return os.Remove(path) // fires
	}
	return filepath.WalkDir(root, cb)
}

// Two literals meet in a phi: both are callbacks.
func Branches(root string, all bool) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	if all {
		cb = func(path string, d fs.DirEntry, err error) error {
			return os.RemoveAll(path) // fires
		}
	}
	return filepath.WalkDir(root, cb)
}

// Overwritten before the walk: only the second is ever passed.
func Overwritten(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // silent
	}
	_ = cb
	cb = func(path string, d fs.DirEntry, err error) error {
		return os.RemoveAll(path) // fires
	}
	return filepath.WalkDir(root, cb)
}

// Assigned after the walk: never passed.
func AssignedAfter(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	err := filepath.WalkDir(root, cb)
	cb = func(path string, d fs.DirEntry, err error) error {
		return os.RemoveAll(path) // silent
	}
	_ = cb
	return err
}

// The variable stays a cell, and a load of a cell resolves to nothing.
func Recursive(root string) error {
	var cb fs.WalkDirFunc
	cb = func(path string, d fs.DirEntry, err error) error {
		if d.IsDir() {
			return filepath.WalkDir(path, cb)
		}
		return os.Remove(path) // silent
	}
	return filepath.WalkDir(root, cb)
}

func AddressTaken(root string) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // silent
	}
	p := &cb
	_ = p
	return filepath.WalkDir(root, *p)
}

var global = func(path string, d fs.DirEntry, err error) error {
	return os.Remove(path) // silent
}

func Global(root string) error { return filepath.WalkDir(root, global) }

// A walk in a package-level initializer is in no source function.
var _ = filepath.WalkDir(".", func(path string, d fs.DirEntry, err error) error {
	return os.Remove(path) // silent
})

func Slice(root string) error {
	cbs := []fs.WalkDirFunc{func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // silent
	}}
	return filepath.WalkDir(root, cbs[0])
}

// The other entry point, whose callback is the third argument.
func FS(root fs.FS) error {
	cb := func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	}
	return fs.WalkDir(root, ".", cb)
}

// The walk itself is a value too, and may be deferred or a goroutine.
func WalkValue(root string) error {
	walk := filepath.WalkDir
	return walk(root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	})
}

func Deferred(root string) {
	defer filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	})
	go filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	})
}

// A walk inside a literal, a method and a generic function.
func Nested(root string) func() error {
	return func() error {
		return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
			return os.Remove(path) // fires
		})
	}
}

type walker struct{ root string }

func (w *walker) Walk() error {
	return filepath.WalkDir(w.root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	})
}

func Generic[T any](root string, _ T) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // fires
	})
}

// A method expression's callback takes the receiver first; a method value's
// wrapper takes the path but holds no sink.
type name string

func (n name) visit(d fs.DirEntry, err error) error {
	return os.Remove(string(n)) // silent
}

func (w *walker) visit(path string, d fs.DirEntry, err error) error {
	return os.Remove(path) // silent
}

func MethodValue(w *walker) error { return filepath.WalkDir(w.root, w.visit) }

func Dead(root string) error {
	return nil
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		return os.Remove(path) // silent
	})
}
