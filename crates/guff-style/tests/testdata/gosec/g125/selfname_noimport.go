package url

// No net/url import in this file: the bare calls do not resolve.
func selfNameNoImport(b, v string) {
	_, _ = JoinPath(b, v)
}
