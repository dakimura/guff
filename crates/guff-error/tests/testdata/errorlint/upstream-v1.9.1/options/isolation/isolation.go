package testdata

import (
	"fmt"
	"io"

	"example.com/pkg"
)

// This should be flagged by an analyzer that was not configured to allow it, even if another
// analyzer was.
func CustomPackageCompare(r io.Reader) {
	err := pkg.Read(r)
	if err == io.EOF { // want "comparing with == will fail on wrapped errors. Use errors.Is to check for a specific error"
		fmt.Println(err)
	}
}

// This should be flagged by an analyzer that was not configured to allow it, even if another
// analyzer was.
func CustomPackageWildcard() {
	err := pkg.MagicOne()
	if err == pkg.ErrMagicOne { // want "comparing with == will fail on wrapped errors. Use errors.Is to check for a specific error"
		fmt.Println(err)
	}
}
