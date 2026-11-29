package a

// A second IndexAddr on the same array keeps it live, so each index shape
// gets its own function. The message prints the index with %s, i.e. the
// ssa.Value's String().

var gi int

func idxParam(i int)          { var a [8]int; a[i] = 1 }
func idxUint(u uint)          { var a [8]int; a[u] = 1 }
func idxByte(b byte)          { var a [8]int; a[b] = 1 }
func idxBinop(i int)          { var a [8]int; a[i+1] = 1 }
func idxBinop2(i, j int)      { var a [8]int; a[i*j-1] = 1 }
func idxConv(i int)           { var a [8]int; a[uint8(i)] = 1 }
func idxTypedConst()          { const k int16 = 3; var a [8]int; a[k] = 1 }
func idxRune()                { var a [8]int; a['\x01'] = 1 }
func idxLocal()               { j := 2; var a [8]int; a[j] = 1 }
func idxLen(s []int)          { var a [8]int; a[len(s)] = 1 }
func idxLoad(p *int)          { var a [8]int; a[*p] = 1 }
func idxField(o Outer)        { var a [8]int; a[o.n] = 1 }
func idxGlobal()              { var a [8]int; a[gi] = 1 }
func idxSlice(s []int)        { var a [8]int; a[s[0]] = 1 }
func idxMap(m map[string]int) { var a [8]int; a[m["k"]] = 1 }
func idxCall(f func() int)    { var a [8]int; a[f()] = 1 }
func idxNeg(i int)            { var a [8]int; a[-i] = 1 }
func idxStruct(t T1)          { var a [8]int; a[t.x] = 1 }
func idxNamed(a Arr, i int)   { a[i%3] = 1 }
