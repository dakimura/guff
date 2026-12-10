package p

import . "net/url"

func dotForm(base, v string) {
	_, _ = JoinPath(base, v) // silent upstream: dot import
	u := &URL{}
	_ = u.JoinPath(v) // G125
}
