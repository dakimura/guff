// An inner literal of a `[]*T` has the type `*T`, which upstream does not take
// for a struct: no field is used by position, and a key is read, not written.
package literals

// slptrkey

type TSlptrkey struct{ f, g int }

func FSlptrkey() any { return []*TSlptrkey{{f: 1}} }

// slptrun

type TSlptrun struct{ f, g int }

func FSlptrun() any { return []*TSlptrun{{1, 2}} }

// mapptrun

type TMapptrun struct{ f, g int }

func FMapptrun() any { return map[string]*TMapptrun{"a": {1, 2}} }

// mapkeyptr

type TMapkeyptr struct{ f, g int }

func FMapkeyptr() any { return map[*TMapkeyptr]int{{f: 1}: 2} }

// arrvalun

type TArrvalun struct{ f, g int }

func FArrvalun() any { return [...]TArrvalun{{1, 2}} }

// slptrdef

type TSlptrdef struct{ f, g int }

type PSlptrdef *TSlptrdef

func FSlptrdef() any { return []PSlptrdef{{1, 2}} }

// slptrgen

type TSlptrgen[P any] struct{ f, g P }

func FSlptrgen() any { return []*TSlptrgen[int]{{f: 1}} }

func GSlptrgen[Q any](q Q) any { return []*TSlptrgen[Q]{{q, q}} }

// keyval

type TKeyval struct{ f, g int }

func FKeyval() any { return TKeyval{f: 1} }

// keygen

type TKeygen[P any] struct{ f, g P }

func FKeygen() any { return TKeygen[int]{f: 1} }

func GKeygen[Q any](q Q) any { return []TKeygen[Q]{{g: q}} }

// anonkey

type leafAnonkey struct{ v, w int }

func FAnonkey() any { return struct{ l leafAnonkey }{leafAnonkey{v: 1}} }

// nestlit

type inNestlit struct{ a, b int }

type TNestlit struct {
	x inNestlit
	y *inNestlit
	z []inNestlit
	w map[inNestlit]*inNestlit
}

func FNestlit() any {
	return TNestlit{x: inNestlit{a: 1}, z: []inNestlit{{b: 1}}, w: map[inNestlit]*inNestlit{{a: 1}: {b: 2}}}
}
