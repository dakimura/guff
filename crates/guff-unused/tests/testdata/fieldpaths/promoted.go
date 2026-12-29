// Keys that name a promoted field (Go 1.27) use the embedded fields on the way.
package promoted

import "sync"

// prom1

type innerProm1 struct{ deep, other int }

type TProm1 struct {
	innerProm1
	own int
}

func FProm1() any { return TProm1{deep: 1} }

// prom2

type innerProm2 struct{ deep, other int }

type midProm2 struct {
	innerProm2
	m int
}

type TProm2 struct {
	midProm2
	own int
}

func FProm2() any { return TProm2{deep: 1} }

// promshadow

type aPromshadow struct{ x int }

type bPromshadow struct {
	aPromshadow
	x int
}

type TPromshadow struct{ bPromshadow }

func FPromshadow() any { return TPromshadow{x: 1} }

// promboth

type innerPromboth struct{ deep, other int }

type TPromboth struct {
	innerPromboth
	own int
}

func FPromboth() any {
	return []any{TPromboth{deep: 1, own: 2}, []TPromboth{{other: 1}}, map[string]TPromboth{"a": {deep: 1}}}
}

// promslptr

type innerPromslptr struct{ deep, other int }

type TPromslptr struct {
	innerPromslptr
	own int
}

func FPromslptr() any { return []*TPromslptr{{deep: 1}} }

// promaddr

type innerPromaddr struct{ deep, other int }

type TPromaddr struct {
	innerPromaddr
	own int
}

func FPromaddr() any { return &TPromaddr{deep: 1} }

// promgen

type ginnerPromgen[P any] struct{ deep, other P }

type TPromgen[P any] struct {
	ginnerPromgen[P]
	own int
}

func FPromgen() any { return TPromgen[int]{deep: 1} }

func GPromgen[Q any](q Q) any { return TPromgen[Q]{other: q} }

// promalias

type innerPromalias struct{ deep, other int }

type alPromalias = innerPromalias

type TPromalias struct {
	alPromalias
	own int
}

func FPromalias() any { return TPromalias{deep: 1} }

// promdef

type innerPromdef struct{ deep, other int }

type basePromdef struct {
	innerPromdef
	own int
}

type TPromdef basePromdef

func FPromdef() any { return TPromdef{deep: 1} }

// promanon

type innerPromanon struct{ deep, other int }

func FPromanon() any { return struct{ innerPromanon }{deep: 1} }

// promdead

type innerPromdead struct{ deep, other int }

type TPromdead struct {
	innerPromdead
	own int
}

func deadPromdead() any { return TPromdead{deep: 1} }

func UPromdead(TPromdead) {}

// promexp

type innerPromexp struct{ Deep, other int }

type TPromexp struct {
	innerPromexp
	own int
}

func FPromexp() any { return TPromexp{Deep: 1} }

// embptr

type eEmbptr struct{ q, r int }

type AEmbptr struct{ *eEmbptr }

func FEmbptr(a AEmbptr) any { return a.q }

func GEmbptr() any { return []*AEmbptr{{&eEmbptr{}}} }

// gensrc

type GGensrc[P any] struct {
	gGensrc[P]
	own P
}

type gGensrc[P any] struct{ a, b P }

func FGensrc[Q any](q Q) any { return []GGensrc[Q]{{a: q}} }

// promstd

type TPromstd struct {
	sync.Mutex
	n int
}

func FPromstd() any { return &TPromstd{n: 1} }
