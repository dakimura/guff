// Package keys has one finding per gosec option, for the cases that spell the
// same `config` in different ways (dotted, nested, upper and lower case).
package keys

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"os"
)

func fallible() error { return nil }

// calls is G104: the configured call list and `global.audit`.
func calls(r io.Reader, w io.Writer) {
	var n int
	fmt.Fscanf(r, "%d", &n)
	fmt.Fscan(r, &n)
	os.Setenv("A", "b")
	os.Remove("a")
	var buf bytes.Buffer
	buf.WriteTo(w)
	_ = fallible()
}

// names is G101's `pattern`.
func names() (string, string) {
	password := "Zx9#kQ2!vLp0"
	example := "Zx9#kQ2!vLp0"
	return password, example
}

// entropy is the other five G101 options: a value that only `ignore_entropy`
// reports, one `entropy_threshold` decides, a short one, one whose first bytes
// are dull, and one `per_char_threshold` decides.
func entropy() []string {
	password := "aaaaaaaaaaaa"
	password2 := "correcthorse"
	password3 := "Zx9#kQ"
	password4 := "aaaaaaaaaaaaaaaaZx9#kQ2!vLp0Wm7$"
	password5 := "tree9lamp3forkk2"
	return []string{password, password2, password3, password4, password5}
}

type login struct {
	Password string `json:"password"`
}

type sample struct {
	Example string `json:"example"`
}

// secrets is G117's `pattern`.
func secrets(l login, s sample) ([]byte, []byte) {
	a, _ := json.Marshal(l)
	b, _ := json.Marshal(s)
	return a, b
}

// modes is G301, G302 and G306, whose option is the rule itself.
func modes() {
	os.Mkdir("a", 0o755)
	os.Chmod("a", 0o640)
	os.WriteFile("a", nil, 0o644)
}

// directives is `global.nosec`, `global.#nosec` and `global.nosec-require-*`.
func directives() {
	os.Remove("a") // #nosec
	os.Remove("a") // #nosec G104
	os.Remove("a") // #nosec G104 -- because
	os.Remove("a") // #skipit
}

// empty has no entropy at all, which is enough for a threshold of zero.
func empty() string {
	password := ""
	return password
}
