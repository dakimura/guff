//go:build go1.18

package main

func older() {
	_ = min(1, 2)
	for range 3 {
	}
}
