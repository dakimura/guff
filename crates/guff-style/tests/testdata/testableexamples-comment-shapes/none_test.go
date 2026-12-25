package p

import (
	"fmt"
	"testing"
)

func TestF(t *testing.T) {}

// Not examples: a method, a parameter, a result, a lower-case suffix.

type example struct{}

func (example) Example() { fmt.Println("a") }

func ExampleT_param(x int) { fmt.Println(x) }

func ExampleT_result() int { return 1 }

func Examplelower() { fmt.Println("a") }
