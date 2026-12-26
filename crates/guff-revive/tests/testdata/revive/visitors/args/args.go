// Package args is linted with arguments given to the rules.
package args

import (
	"bytes"
	"fmt"
	"os"
	"strings"
)

type closer struct{ next *closer }

func (*closer) Close() error { return nil }
func (c closer) Flush() error { return nil }

func write() error { return nil }

func calls(c *closer, b *strings.Builder, buf bytes.Buffer) {
	fmt.Println()
	fmt.Fprintf(os.Stderr, "x")
	(fmt.Println)()
	write()
	c.Close()
	c.next.Close()
	c.Flush()
	b.WriteString("x")
	buf.WriteString("x")
	defer c.Close()
	go c.Flush()
	func() error { return nil }()
	os.Remove("x")
}

func asserts(v any) {
	n, _ := v.(int)
	_, _ = v.(string)
	_ = v.(bool)
	m, _ := (v.(int))
	fmt.Print(n, m, v.(int))
	switch v.(type) {
	}
	switch v.(string) {
	case v.(string):
	}
	for range v.([]int) {
	}
	go fmt.Print(v.(int))
	defer fmt.Print(v.(int))
	_ = map[string]any{"a": v.(int)}
	if v.(bool) {
		return
	}
}

func unused(aUnused, b, cUnused int, _ string) {}
func (aUnused closer) one() {}
func (b closer) two() {}

func unnamed(int, string, bool, ...any) {}
func named(aUnused, bUnused int, cUnused string) {}
