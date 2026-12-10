package p

import "net/url"

type box[T any] struct{ u T }

type aliasURL = url.URL
type aliasPtr = *url.URL

func typeShapes(bx box[*url.URL], v string) {
	_ = bx.u.JoinPath(v) // G125: instantiated field
	var a *aliasURL
	_ = a.JoinPath(v) // silent upstream: type string names the alias
	var ap aliasPtr
	_ = ap.JoinPath(v) // silent upstream
	var av aliasURL
	_ = av.JoinPath(v) // silent upstream
}
