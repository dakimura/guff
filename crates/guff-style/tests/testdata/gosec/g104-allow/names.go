// Package names declares variables named like the listed packages; from another
// file gosec sees only their names.
package names

type pkgLike struct{}

func (pkgLike) Read([]byte) (int, error)   { return 0, nil }
func (pkgLike) Unsetenv(string) error      { return nil }
func (pkgLike) Println(...any) error       { return nil }
func (pkgLike) Fscanf(string) (int, error) { return 0, nil }

var rand, os, fmt pkgLike

type T struct{}

func (T) Println() error { return nil }

func here() {
	rand.Read(nil)
	os.Unsetenv("")
	fmt.Println()
	fmt.Fscanf("")
	T{}.Println()
	T.Println(T{})
}
