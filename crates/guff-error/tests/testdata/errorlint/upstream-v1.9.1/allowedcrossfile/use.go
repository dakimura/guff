package allowedcrossfile

import (
	"errors"
	"fmt"
	"io"
	"strings"
)

var errOther = errors.New("other")

// This should NOT be flagged: the variable is only assigned from an allowed function.
func CompareAllowedCrossFile(r *strings.Reader) {
	_, errRead = r.ReadByte()
	if errRead == io.EOF {
		fmt.Println("EOF")
	}
}

// This should be flagged: the variable is also assigned from a function that is not allowed.
var errMixed error

func CompareMixedAssignments(r *strings.Reader) {
	_, errMixed = r.ReadByte()
	errMixed = fmt.Errorf("wrapped: %w", errMixed)
	if errMixed == io.EOF { // want `comparing with == will fail on wrapped errors. Use errors.Is to check for a specific error`
		fmt.Println("EOF")
	}
	_ = errOther
}
