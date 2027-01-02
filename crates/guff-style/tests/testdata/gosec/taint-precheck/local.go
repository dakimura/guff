// Package local has sinks that no caller has a say in.
package local

import (
	"fmt"
	"log"
	"os"
	"os/exec"
)

func direct() {
	_ = exec.Command(os.Getenv("CMD")) // want
}

func constant() {
	_ = exec.Command("ls", "-l")
	log.Print("static")
}

func inClosure() {
	f := func() { _ = exec.Command(os.Getenv("CMD")) } // want
	f()
}

// The guard of G705 rejects every writer that is not a ResponseWriter.
func guarded() {
	fmt.Fprintf(os.Stderr, "%s", os.Args[0])
}

func use() {
	direct()
	constant()
	inClosure()
	guarded()
}
