// Package use imports seven cgo dependencies. Each finding needs the type of
// something the dependency declares.
// On Linux `net` and `os/user` are cgo packages too.
package use

import (
	"fmt"
	"net"
	"os/user"

	"example.com/dep/aliased"
	"example.com/dep/api"
	"example.com/dep/body"
	"example.com/dep/hidden"
	"example.com/dep/named"
	"example.com/dep/split"
	"example.com/dep/sumtype"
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

func unexportedOnly() {
	hidden.Current()
	u, _ := hidden.Current()
	u.Size()
	fmt.Printf("%d\n", u.Name)
	var small [hidden.Limit]int
	fmt.Printf("%s\n", small)
}

func standardLibrary() {
	net.Dial("tcp", "")
	c, _ := net.Dial("tcp", "")
	c.Close()
	fmt.Printf("%d\n", net.JoinHostPort("", ""))
	user.Current()
	u, _ := user.Current()
	fmt.Printf("%d\n", u.Uid)
	u.GroupIds()
}

func methodOfAnAlias() {
	n, _ := (&aliased.Handle{}).Fd()
	fmt.Printf("%s\n", n)
}

func sumType(s sumtype.Shape) {
	switch s.(type) {
	case sumtype.Circle, sumtype.Square:
	}
	switch s.(type) {
	case sumtype.Circle:
	}
}

var _ = []func(){
	bodyOnly, inAPI, throughAlias, generatedName, unexportedOnly, standardLibrary, methodOfAnAlias,
	func() { sumType(nil) },
}
