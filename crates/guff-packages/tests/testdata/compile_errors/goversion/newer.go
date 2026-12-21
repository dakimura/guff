//go:build go1.21

package main

func newer() {
	_ = min(1, 2)
	for range 3 {
	}
}
