package a

// Declared and used only in this file, after extra.go: shadowing it from
// extra.go (an earlier file) lies outside the span.
var onlyHere int

func useOnlyHere() int { return onlyHere }

// Shadows pkgVar (declared in extra.go, used after it there): not inside the
// span, since the last use is in extra.go.
func shadowsFromLater() {
	pkgVar := 3
	_ = pkgVar
}

// Shadows late (extra.go): late is not used after this point either.
func shadowsOnlyHere() {
	if true {
		onlyHere := 1
		_ = onlyHere
	}
	_ = onlyHere
}
