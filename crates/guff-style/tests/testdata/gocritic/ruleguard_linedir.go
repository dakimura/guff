// ruleguard capture rendering under a `//line` directive: nodeText slices the
// file by its real offsets, so a capture after a mid-file `//line` is still
// the source as written. Run through golangci-lint 2.16.0 with gocritic
// enable-all; the golden case gocritic-ruleguard-capture pins the result.

package rgcapture

func lineDirective(s string) {
	_ = len(s+"x") <= 0
//line ruleguard_linedir_other.go:40
	_ = len(s+"y") <= 0
	_ = s[len(s+"z") : len(s+"z")]
}
