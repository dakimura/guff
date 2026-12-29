// Package use imports four cgo dependencies. Each finding needs the type of
// something the dependency declares.
package use

import (
	"fmt"

	"example.com/dep/api"
	"example.com/dep/body"
	"example.com/dep/named"
	"example.com/dep/split"
)

func bodyOnly() {
	body.Twice(1)
	body.Hook(2)
	var g body.Guard
	g.Close()
	h := g
	fmt.Println(h.N, body.Old(3))
	fmt.Printf("%s\n", g.N)
}

func inAPI() {
	api.New()
	h, _ := api.New()
	fmt.Printf("%s %s\n", h.N, h.P)
	fmt.Printf("%s\n", api.Count)
	var small [api.Limit]int
	fmt.Println(small[0], len(small) == 7)
	fmt.Printf("%s\n", small)
}

func throughAlias() {
	split.Open()
	b, _ := split.Open()
	fmt.Printf("%s\n", b.N)
}

func generatedName() {
	named.Get()
	r, _ := named.Get()
	fmt.Printf("%s %s\n", r.N, named.One())
}

var _ = []func(){bodyOnly, inAPI, throughAlias, generatedName}
