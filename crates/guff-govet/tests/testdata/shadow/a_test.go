package a

import "testing"

func TestShadow(t *testing.T) {
	if true {
		t := t
		_ = t
	}
	if true {
		var err error
		if err := errorsNew(); err != nil {
			t.Fatal(err)
		}
		_ = err
	}
}

func errorsNew() error { return nil }

func usesTv() int { return tv }
