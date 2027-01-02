// Package weak is linted with a config whose values have the wrong YAML type.
package weak

import "os"

// Long is a function with a name and a comment that is too long
func Long(a, b bool) (recieved, langauge int) {
	os.Remove("a")
	_ = os.Remove("b")
	os.Chdir("c")
	os.Unsetenv("d")
	if a {
		return 1, 2
	}
	if b {
		return 3, 4
	}
	return 0, 0
}

func Undocumented() {}
