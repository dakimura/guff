// Package creds has literals that look like a secret, with and without the
// entropy of one.
package creds

import "fmt"

func use() {
	flat := "AKIAAAAAAAAAAAAAAAAA"
	fmt.Println(flat)
	varied := "AKIAI44QH8DHBEXAMPLE" // want
	fmt.Println(varied)
	long := "github_pat_" + "x"
	fmt.Println(long)
	if varied == "AKIAAAAAAAAAAAAAAAAA" || varied == "ASIAI44QH8DHBEXAMPLE" { // want
		return
	}
	neither := "9f8s7Qz!k2Lw0pXv#uTeR6bNm"
	fmt.Println(neither)
}
