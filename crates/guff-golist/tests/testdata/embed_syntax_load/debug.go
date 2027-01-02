//go:debug nosuchsetting=1
package main

import "embed"

//go:embed dist/*
var FS embed.FS

// TODO: note in the command
func main() { _ = FS }
