package testpkg

import "errors"

func fn() (func(), error) {
	return nil, errors.New("")
}

func deferValidIdent() {
	f, err := fn()
	if err != nil {
		panic(err)
	}
	defer f()
}

func deferInvalidErrChecking() {
	f, _ := fn()
	if _, err := fn(); err != nil {
		panic(err)
	} // want `missing whitespace below this line \(after-block\)`
	defer f()
}

func deferInvalidIdent(f func()) {
	_, err := fn()
	if err != nil {
		panic(err)
	} // want `missing whitespace below this line \(after-block\)`
	defer f()
}

func deferNotErrCheck(f func()) {
	x, err := fn()
	if x != nil {
		panic(err)
	} // want `missing whitespace below this line \(after-block\)`
	defer f()
}
