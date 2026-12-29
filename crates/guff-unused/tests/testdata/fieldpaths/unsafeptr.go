// Converting to or from `unsafe.Pointer` uses every field, through nested structs
// and arrays but not through pointers.
package unsafeptr

import "unsafe"

// uarr

type leafUarr struct{ v, w int }

type AUarr struct {
	l [2]leafUarr
	k int
}

func FUarr(a *AUarr) unsafe.Pointer { return unsafe.Pointer(a) }

// uarrarr

type leafUarrarr struct{ v, w int }

type AUarrarr struct{ l [2][3]leafUarrarr }

func FUarrarr(a *AUarrarr) unsafe.Pointer { return unsafe.Pointer(a) }

// uslice

type leafUslice struct{ v, w int }

type AUslice struct {
	l []leafUslice
	p *leafUslice
	m map[int]leafUslice
}

func FUslice(a *AUslice) unsafe.Pointer { return unsafe.Pointer(a) }

// uanonmid

type leafUanonmid struct{ v, w int }

type AUanonmid struct{ q struct{ l leafUanonmid } }

func FUanonmid(a *AUanonmid) unsafe.Pointer { return unsafe.Pointer(a) }

// uanon

type leafUanon struct{ v, w int }

func FUanon(a *struct{ l leafUanon }) unsafe.Pointer { return unsafe.Pointer(a) }

// ufrom

type leafUfrom struct{ v, w int }

type AUfrom struct {
	l leafUfrom
	k int
}

func FUfrom(p unsafe.Pointer) any { return (*AUfrom)(p) }

// ufromanon

type leafUfromanon struct{ v, w int }

func FUfromanon(p unsafe.Pointer) any { return (*struct{ l leafUfromanon })(p) }

// uarrtop

type leafUarrtop struct{ v, w int }

type AUarrtop struct{ l leafUarrtop }

func FUarrtop() any { return unsafe.Pointer(&[2]AUarrtop{}) }

// uarrfrom

type leafUarrfrom struct{ v, w int }

func FUarrfrom(p unsafe.Pointer) any { return (*[2]leafUarrfrom)(p) }

// uptrptr

type leafUptrptr struct{ v, w int }

func FUptrptr(p **leafUptrptr) any { return unsafe.Pointer(p) }

// ugen

type glUgen[P any] struct{ v, w P }

type AUgen[P any] struct {
	l glUgen[P]
	k P
}

func FUgen(a *AUgen[int]) any { return unsafe.Pointer(a) }

// ugenin

type glUgenin[P any] struct{ v, w P }

type AUgenin[P any] struct {
	l glUgenin[P]
	k P
}

func FUgenin[Q any](a *AUgenin[Q]) any { return unsafe.Pointer(a) }

// ugenarg

type leafUgenarg struct{ v, w int }

type AUgenarg[P any] struct{ l P }

func FUgenarg(a *AUgenarg[leafUgenarg]) any { return unsafe.Pointer(a) }

// udef

type leafUdef struct{ v, w int }

type AUdef leafUdef

func FUdef(a *AUdef) any { return unsafe.Pointer(a) }

// ualias

type leafUalias struct{ v, w int }

type upUalias = unsafe.Pointer

type AUalias = leafUalias

func FUalias(a *AUalias) any { return upUalias(a) }

// udead

type leafUdead struct{ v, w int }

type AUdead struct {
	l leafUdead
	k int
}

func deadUdead(a *AUdead) unsafe.Pointer { return unsafe.Pointer(a) }

func GUdead(AUdead) {}

// upself

type AUpself struct {
	next *AUpself
	k    [1]struct{ z *AUpself }
}

func FUpself(a *AUpself) any { return unsafe.Pointer(a) }

// uparen

type leafUparen struct{ v, w int }

func FUparen(a *leafUparen) any { return (unsafe.Pointer)((a)) }

// uuintptr

type leafUuintptr struct{ v, w int }

func FUuintptr(a *leafUuintptr) any { return uintptr(unsafe.Pointer(a)) }

// ufuncparam

type leafUfuncparam struct{ v, w int }

func takeUfuncparam(p unsafe.Pointer) {}

func FUfuncparam(p unsafe.Pointer) { takeUfuncparam(p) }

func GUfuncparam(leafUfuncparam) {}

// ufuncret

type leafUfuncret struct{ v, w int }

func mkUfuncret(p unsafe.Pointer) *leafUfuncret { return nil }

func FUfuncret(p unsafe.Pointer) any { return mkUfuncret(p) }
