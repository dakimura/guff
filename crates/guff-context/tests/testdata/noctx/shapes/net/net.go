// A package named net that does not import "net": analysisutil.ObjectOf
// falls back to this package's own scope, so its Listen and Dial are
// reported under their own full names with an empty message.
package net

func Listen() {}

func Dial() int { return 0 }

func use() {
	Listen()
	_ = Dial()
}
