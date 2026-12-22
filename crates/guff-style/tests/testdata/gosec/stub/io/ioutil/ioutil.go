package ioutil

import "os"

func ReadFile(filename string) ([]byte, error)                       { return nil, nil }
func WriteFile(filename string, data []byte, perm os.FileMode) error { return nil }
func ReadDir(dirname string) ([]os.FileInfo, error)                  { return nil, nil }
