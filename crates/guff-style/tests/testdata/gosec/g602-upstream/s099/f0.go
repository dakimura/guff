package main

import "fmt"

func main() {
	var a []int
	var b []int
	if len(a) == 3 {
		fmt.Println(a[2])
	}
	if len(b) == 5 {
		fmt.Println(b[2])
	}
}
