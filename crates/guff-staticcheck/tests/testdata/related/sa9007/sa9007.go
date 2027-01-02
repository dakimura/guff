package sa9007

import (
	"os"
	"path/filepath"
)

type T struct{ d string }

func direct() {
	os.RemoveAll(os.TempDir())
	_ = os.RemoveAll((os.TempDir()))
	os.RemoveAll(os.TempDir() + "/x")
	os.RemoveAll(filepath.Join(os.TempDir(), "x"))
}

func variable() {
	d := os.TempDir()
	defer os.RemoveAll(d)
	go os.RemoveAll(d)
	if err := os.RemoveAll(d); err != nil {
	}
}

func dirs() {
	h, _ := os.UserHomeDir()
	os.RemoveAll(h)
	c, err := os.UserCacheDir()
	if err != nil {
		return
	}
	defer os.RemoveAll(c)
	var f string
	f, err = os.UserConfigDir()
	os.RemoveAll(f)
	w, _ := os.Getwd()
	os.RemoveAll(w)
}

func reassigned(b bool) {
	d := os.TempDir()
	if b {
		d = "x"
	}
	os.RemoveAll(d)
	e := os.TempDir()
	e = e + "/x"
	os.RemoveAll(e)
	f := os.TempDir()
	if b {
		f = os.TempDir()
	}
	os.RemoveAll(f)
}

func loop() {
	d := os.TempDir()
	for i := 0; i < 3; i++ {
		os.RemoveAll(d)
	}
}

func captured() {
	d := os.TempDir()
	defer func() { os.RemoveAll(d) }()
	defer func() { os.RemoveAll(os.TempDir()) }()
}

func field() {
	t := T{os.TempDir()}
	os.RemoveAll(t.d)
}

func (T) method() {
	os.RemoveAll(
		os.TempDir(),
	)
}

func viaValue() {
	f := os.RemoveAll
	f(os.TempDir())
	g := os.TempDir
	os.RemoveAll(g())
	os.Remove(os.TempDir())
	os.RemoveAll(string(os.TempDir()))
	type S string
	os.RemoveAll(string(S(os.TempDir())))
}

func gen[P any]() { os.RemoveAll(os.TempDir()) }

var _ = os.RemoveAll(os.TempDir())

func _() { os.RemoveAll(os.TempDir()) }

func dead() {
	return
	os.RemoveAll(os.TempDir())
}

func init() { os.RemoveAll(os.TempDir()) }
