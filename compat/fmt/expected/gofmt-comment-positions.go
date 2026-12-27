package /* name */ p

type t struct {
	A    string/* before the tag */ `json:"a"`
	B    int/* before the tag */ `json:"b"` // after
	C, D bool/* ab */ `json:"c"`
}

type u struct {
	A string /* only field */ `json:"a"`
}

func /* f */ f() {
	/* l */ L:
	for {
		if true {
			break /* to */ L
		}
		continue /* to */ L
	}
}

func /* g */
g() {
}

func (t) /* m */ m() {}

var builtin = once(func() *assetfs. // d
					Layer {
	return assetfs.Bindata("builtin(bindata)", assetfs.NewEmbeddedFS(bindata), more, and.More())
})
