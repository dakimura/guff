package filepath

import (
	"io/fs"
	"os"
)

type WalkFunc func(path string, info os.FileInfo, err error) error

func Walk(root string, fn WalkFunc) error {
	return nil
}

func WalkDir(root string, fn fs.WalkDirFunc) error {
	return nil
}

func Clean(path string) string { return path }

func Dir(path string) string { return path }

func ToSlash(path string) string { return path }

func Join(elem ...string) string { return "" }

func Base(path string) string                       { return path }
func Abs(path string) (string, error)               { return path, nil }
func Rel(basepath, targpath string) (string, error) { return "", nil }

func EvalSymlinks(path string) (string, error) { return path, nil }
