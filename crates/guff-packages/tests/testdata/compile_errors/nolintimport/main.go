package main

import (
	_ "example.com/none/plain"
	_ "example.com/none/bare"      //nolint
	_ "example.com/none/all"       //nolint:all
	_ "example.com/none/typecheck" //nolint:typecheck
	_ "example.com/none/other"     //nolint:errcheck
	//nolint:typecheck
	_ "example.com/none/above"
)

func main() {}
