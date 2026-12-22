package os

import (
	"io/fs"
	"time"
)

type FileMode uint32

const ModePerm FileMode = 0777

type File struct{}

// Only `Write`: enough to be an `io.Writer`, and deliberately *not* enough to
// be an `http.ResponseWriter`. G705's guard turns on exactly that difference.
func (f *File) Write(p []byte) (int, error) { return 0, nil }

func (f *File) Chmod(mode FileMode) error { return nil }
func (f *File) Chown(uid, gid int) error  { return nil }
func (f *File) Close() error              { return nil }

var (
	Stdout *File
	Stderr *File
)

type FileInfo interface{}
type DirEntry = fs.DirEntry

func Mkdir(name string, perm FileMode) error                       { return nil }
func MkdirAll(path string, perm FileMode) error                    { return nil }
func OpenFile(name string, flag int, perm FileMode) (*File, error) { return nil, nil }
func Chmod(name string, mode FileMode) error                       { return nil }
func WriteFile(name string, data []byte, perm FileMode) error      { return nil }
func Create(name string) (*File, error)                            { return nil, nil }
func TempDir() string                                              { return "/tmp" }
func Remove(name string) error                                     { return nil }
func RemoveAll(path string) error                                  { return nil }
func Getenv(key string) string                                     { return "" }
func ReadFile(name string) ([]byte, error)                         { return nil, nil }
func Open(name string) (*File, error)                              { return nil, nil }
func Stat(name string) (FileInfo, error)                           { return nil, nil }
func Lstat(name string) (FileInfo, error)                          { return nil, nil }
func Rename(oldpath, newpath string) error                         { return nil }
func Chown(name string, uid, gid int) error                        { return nil }
func Lchown(name string, uid, gid int) error                       { return nil }
func Chtimes(name string, atime time.Time, mtime time.Time) error  { return nil }
func Symlink(oldname, newname string) error                        { return nil }
func Link(oldname, newname string) error                           { return nil }
func ReadDir(name string) ([]DirEntry, error)                      { return nil, nil }
func Truncate(name string, size int64) error                       { return nil }
func Environ() []string                                            { return nil }
func StartProcess(name string, argv []string, attr interface{}) (*Process, error) {
	return nil, nil
}

// Root is `os.Root` (Go 1.24+). Its methods are declared in package `os` and
// share four names with the package-level functions above, which is what makes
// it the shape G304 gets wrong when a port resolves the *callee's* package
// instead of the receiver: `root.Open(p)` is not `os.Open(p)`.
type Root struct{}

func (r *Root) Open(name string) (*File, error)                              { return nil, nil }
func (r *Root) Create(name string) (*File, error)                            { return nil, nil }
func (r *Root) OpenFile(name string, flag int, perm FileMode) (*File, error) { return nil, nil }
func (r *Root) ReadFile(name string) ([]byte, error)                         { return nil, nil }
func (r *Root) Remove(name string) error                                     { return nil }
func (r *Root) Mkdir(name string, perm FileMode) error                       { return nil }
func (r *Root) OpenRoot(name string) (*Root, error)                          { return nil, nil }

type Process struct{}

// Args is a *source* for every taint rule: the key is "os.Args", matched on the
// package-level variable itself (gosec's `*ssa.Global` arm).
var Args []string

const O_RDONLY = 0
