package sa9007more

import (
	"os"
	. "os"
	o "os"
)

func use(any) {}

func addr() {
	d := os.TempDir()
	os.RemoveAll(d)
	use(&d)
	os.RemoveAll(d)
	e := os.TempDir()
	defer func() { e = "" }()
	os.RemoveAll(e)
	f := os.TempDir()
	_ = &f
	os.RemoveAll(f)
}

func forms() {
	RemoveAll(TempDir())
	o.RemoveAll(o.TempDir())
	var h, _ = os.UserHomeDir()
	os.RemoveAll(h)
	var x, err = os.UserCacheDir()
	os.RemoveAll(x)
	_ = err
	if c, err := os.UserConfigDir(); err == nil {
		os.RemoveAll(c)
	}
	d, _ := (os.UserHomeDir())
	os.RemoveAll((d))
	ptr := new(string)
	*ptr = os.TempDir()
	os.RemoveAll(*ptr)
	arr := []string{os.TempDir()}
	os.RemoveAll(arr[0])
	for _, a := range arr {
		os.RemoveAll(a)
	}
}

func branches(b bool) string {
	var d string
	if b {
		d = os.TempDir()
	} else {
		d = os.TempDir()
	}
	os.RemoveAll(d)
	var e string
	if b {
		e = os.TempDir()
		os.RemoveAll(e)
	}
	f, err := os.UserHomeDir()
	if err != nil {
		f = "x"
	}
	os.RemoveAll(f)
	return e
}

func ret() (dir string, err error) {
	dir, err = os.UserHomeDir()
	os.RemoveAll(dir)
	return
}

func deferred() {
	d := os.TempDir()
	defer func(s string) { os.RemoveAll(s) }(d)
	defer func() {
		if err := os.RemoveAll(d); err != nil {
			panic(err)
		}
	}()
	d2 := os.TempDir()
	defer os.RemoveAll(d2)
}

type fs struct{}

func (fs) RemoveAll(string) {}

func method(f fs) { f.RemoveAll(os.TempDir()) }
