// `structs.HostLayout` reaches into the structs held by value.
package hostlayout

import "structs"

// hostnest

type leafHostnest struct{ v, w int }

type AHostnest struct {
	_ structs.HostLayout
	l leafHostnest
	m [2]leaf2Hostnest
	p *leaf3Hostnest
}

type leaf2Hostnest struct{ a int }

type leaf3Hostnest struct{ b int }

func FHostnest(AHostnest) {}

// hostanon

type leafHostanon struct{ v, w int }

type AHostanon struct {
	structs.HostLayout
	q struct{ l leafHostanon }
}

func FHostanon(AHostanon) {}

// hostgen

type glHostgen[P any] struct{ v P }

type AHostgen[P any] struct {
	_ structs.HostLayout
	l glHostgen[P]
}

func FHostgen(AHostgen[int]) {}

// hostlocal

type leafHostlocal struct{ v, w int }

func FHostlocal() any {
	type A struct {
		_ structs.HostLayout
		l leafHostlocal
	}
	return A{}
}
