package fs

type FS interface {
	Open(name string) (File, error)
}

type File interface{ Close() error }

type DirEntry interface {
	Name() string
	IsDir() bool
}

type WalkDirFunc func(path string, d DirEntry, err error) error

func WalkDir(fsys FS, root string, fn WalkDirFunc) error { return nil }
