// Package paths is gosec's G122 seen from the sink: which arguments
// `pathDependsOn` traces back to the callback's first parameter, and which
// calls are sinks.
package paths

import (
	"io/fs"
	"io/ioutil"
	"os"
	"path/filepath"
	"strings"
	"time"
)

type entry struct {
	path string
	mode os.FileMode
}

func sink(string) string { return "x" }

func pair(p string) (string, error) { return p, nil }

func Derived(root string, names map[string]string, list []string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		_ = os.Remove("/tmp/" + path)                // fires
		_ = os.Remove(filepath.Clean(path))          // fires
		_ = os.Remove(sink(path))                    // fires
		_ = os.Remove(filepath.Join(root, path))     // silent
		_ = os.Remove(path[1:])                      // fires
		_ = os.Remove(root[len(path):])              // fires
		_ = os.Remove(string([]byte(path)))          // fires
		_ = os.Remove(names[path])                   // silent
		_ = os.Remove(list[len(path)])               // fires
		_ = os.Remove(d.Name())                      // silent
		_ = os.Remove(root)                          // silent
		_ = os.Remove(strings.TrimSuffix(path, "x")) // fires
		p, _ := pair(path)
		_ = os.Remove(p) // fires
		return nil
	})
}

func Locals(root string, flag bool) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		// Overwritten: the register is the new value.
		p := path
		p = "/etc/hosts"
		_ = os.Remove(p) // silent

		// A phi with the path on one edge.
		q := "/etc/hosts"
		if flag {
			q = path
		}
		_ = os.Remove(q) // fires

		// A shadowed name is another variable.
		{
			path := "/etc/hosts"
			_ = os.Remove(path) // silent
		}

		// A struct field and an array element are cells addressed twice.
		e := entry{path: path}
		_ = os.Remove(e.path) // silent
		var arr [1]string
		arr[0] = path
		_ = os.Remove(arr[0]) // silent

		// A cell that stays a cell is read through its stores.
		s := path
		ptr := &s
		_ = os.Remove(*ptr) // fires
		_ = os.Remove(s)    // fires

		// The use comes before the assignment.
		var late string
		_ = os.Remove(late) // silent
		late = path
		_ = os.Remove(late) // fires
		return nil
	})
}

// The parameter is reassigned, and the sink sees the new value.
func Reassigned(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		path = "/etc/hosts"
		return os.Remove(path) // silent
	})
}

func ReassignedDerived(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		path = strings.ToLower(path)
		return os.Remove(path) // fires
	})
}

// A path captured by an inner literal lives in a cell: the callback's own use
// is still traced, the literal's is a free variable.
func Captured(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		f := func() error { return os.RemoveAll(path) } // silent
		_ = os.Remove(path)                             // fires
		return f()
	})
}

// The same cell, seen through more than a load. The cell's stores are followed
// from a load, a conversion, a `+` and a call argument, not from a slice
// expression, an index or a tuple.
func CapturedDerived(root string, list []string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		_ = os.Remove(func() string { return path }()) // silent
		_ = os.Remove("/tmp/" + path)                  // fires
		_ = os.Remove(filepath.Clean(path))            // fires
		_ = os.Remove(string([]byte(path)))            // fires
		_ = os.Remove(path[1:])                        // silent
		_ = os.Remove(list[len(path)])                 // silent
		p, _ := pair(path)
		_ = os.Remove(p) // silent
		return nil
	})
}

// A loop carries the path through a phi.
func Loop(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		for p := path; p != "/"; p = filepath.Dir(p) {
			_ = os.Remove(p) // fires
		}
		return nil
	})
}

type myString = string

func Named(p myString, d fs.DirEntry, err error) error {
	return os.Remove(p) // fires
}

func ByAlias(root string) error { return filepath.WalkDir(root, Named) }

// No name to mention, so nothing to trace.
func Unnamed(root string) error {
	return filepath.WalkDir(root, func(string, fs.DirEntry, error) error {
		return os.Remove(root) // silent
	})
}

// Every sink, and the calls that look like one. `defer` and `go` report the
// keyword, a plain call its parenthesis.
func Sinks(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		_, _ = os.Open(path)                           // fires
		_, _ = os.OpenFile(path, os.O_RDONLY, 0)       // fires
		_, _ = os.Create(path)                         // fires
		_ = os.WriteFile(path, nil, 0)                 // fires
		_, _ = os.ReadFile(path)                       // fires
		_ = os.RemoveAll(path)                         // fires
		_ = os.Mkdir(path, 0)                          // fires
		_ = os.MkdirAll(path, 0)                       // fires
		_ = os.Chmod(path, 0)                          // fires
		_ = os.Chown(path, 0, 0)                       // fires
		_ = os.Lchown(path, 0, 0)                      // fires
		_ = os.Chtimes(path, time.Time{}, time.Time{}) // fires
		_ = os.Rename(path, root)                      // fires
		_ = os.Rename(root, path)                      // fires
		_ = os.Symlink(root, path)                     // fires
		_ = os.Link(root, path)                        // fires
		_, _ = ioutil.ReadFile(path)                   // fires
		_ = ioutil.WriteFile(path, nil, 0)             // fires
		_ = os.WriteFile(root, []byte(path), 0)        // silent
		_, _ = os.Stat(path)                           // silent
		_, _ = os.Lstat(path)                          // silent
		_, _ = os.ReadDir(path)                        // silent
		_ = os.Truncate(path, 0)                       // silent
		_, _ = ioutil.ReadDir(path)                    // silent
		defer os.Remove(path)                          // fires
		go os.Remove(path)                             // fires
		remove := os.Remove
		_ = remove(path) // fires
		return nil
	})
}

// A method of package os is judged by name as well: `Args[0]` is the receiver,
// which derives from the path. `*os.Root` is the exception.
func Methods(root string, r *os.Root) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		f, _ := os.Open(path) // fires
		_ = f.Chmod(0)        // fires
		_ = f.Chown(0, 0)     // fires
		_ = f.Close()         // silent
		_ = r.Remove(path)    // silent
		_ = r.Mkdir(path, 0)  // silent
		sub, _ := r.OpenRoot(path)
		_ = sub.Remove("x") // silent
		return nil
	})
}

// The same method reached through an embedded field is the method; through a
// method expression or a method value it is a wrapper, which has no package.
type embeds struct{ *os.File }

func Wrappers(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		f, _ := os.Open(path)      // fires
		_ = embeds{f}.Chmod(0)     // silent
		_ = (*os.File).Chmod(f, 0) // silent
		chmod := f.Chmod
		_ = chmod(0) // silent
		return nil
	})
}

func join(first string, rest ...string) string { return first }

// A variadic tail is a slice of a fresh array, which derives from nothing; what
// comes before it, and a slice spread into it, are ordinary arguments.
func Variadic(root string) error {
	return filepath.WalkDir(root, func(path string, d fs.DirEntry, err error) error {
		_ = os.Remove(join(path, root))                        // fires
		_ = os.Remove(join(root, path))                        // silent
		_ = os.Remove(join(root, strings.Split(path, "/")...)) // fires
		_ = os.Remove(strings.Split(path, "/")[0])             // fires
		_ = os.Remove(append([]string{}, path)[0])             // silent
		_ = os.Remove(min(root, path))                         // fires
		return nil
	})
}
