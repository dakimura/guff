package exptostd

import (
	"golang.org/x/exp/maps"
	xmaps "golang.org/x/exp/maps"
)

// Every shape below reaches exptostd's suggested fix. Upstream rebuilds the
// call as a fresh AST node and prints it with an empty FileSet, so the fix
// replaces the *whole* call: comments inside it are dropped, a multi-line
// argument list collapses onto one line, and any argument expression is
// printed, not only identifiers and selectors.

type holder struct {
	m map[string]string
}

func get() map[string]string { return nil }

func clearShapes(m map[string]string, h *holder, ms []map[string]string) {
	maps.Clear(m)
	maps.Clear(h.m)
	maps.Clear(get())
	maps.Clear(ms[0])
	maps.Clear((m))
	maps.Clear(m /* inline */)
	maps.Clear(
		m, // trailing
	)
	maps.Clear(map[string]string{"a": "b"})
	xmaps.Clear(m)
	func() {
		maps.Clear(m)
	}()
}

func keysShapes(m map[string]string, h *holder) {
	_ = maps.Keys(m)
	_ = maps.Keys(h.m)
	_ = maps.Keys(get())
	_ = maps.Values((m))
	_ = maps.Values(m /* inline */)
	_ = maps.Values(
		m, // trailing
	)
	_ = xmaps.Keys(m)
}
