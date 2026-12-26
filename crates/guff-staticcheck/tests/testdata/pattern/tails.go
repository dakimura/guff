// What the last two statements of a block look like to the pattern matcher
// (S1008), and how the condition is negated. Every finding in the golden is golangci-lint 2.16.0's own. Not gofmt'd: it would drop
// the parentheses around a condition.

package tails

type V struct{ b bool }

const Z = 0

func plain(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	}
	return false
}

func outerBlock(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		if a {
			return true
		}
	}
	return false
}

func innerBlock(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		{
			return true
		}
	}
	return false
}

func emptyElse(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	} else {
	}
	return false
}

func emptyStmtElse(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	} else {
		;
	}
	return false
}

func nestedElse(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	} else {
		{
		}
	}
	return false
}

func bothBlocks(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		if a {
			return true
		}
	}
	{
		return false
	}
}

func deepBlocks(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		{
			if a {
				{
					{
						return true
					}
				}
			}
		}
	}
	{
		{
			return false
		}
	}
}

func labelIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if b {
		goto L
	}
	n++
L:
	if a {
		return true
	}
	return false
}

func labelReturn(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if b {
		goto L
	}
	n++
	if a {
		return true
	}
L:
	return false
}

func labelBlock(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if b {
		goto L
	}
	n++
L:
	{
		if a {
			return true
		}
	}
	return false
}

func afterIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if b {
		n++
	}
	if a {
		return true
	}
	return false
}

func afterBlockIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		if b {
			n++
		}
	}
	if a {
		return true
	}
	return false
}

func afterLabelIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	goto L
L:
	if b {
		n++
	}
	if a {
		return true
	}
	return false
}

func afterEmpty(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if b {
		n++
	}
	;
	if a {
		return true
	}
	return false
}

func initIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a := b; a {
		return true
	}
	return false
}

func sameValue(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	}
	return true
}

func parens(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if ((a)) {
		return (true)
	}
	return (false)
}

func shadowTrue(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	true := b
	if a {
		return true
	}
	return false
}

func shadowFalse(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	false := b
	if a {
		return true
	}
	return false
}

func and(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a && b {
		return true
	}
	return false
}

func elseUsed(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	} else {
		n++
	}
	return false
}

func twoInBlock(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		if a {
			return true
		}
		n++
	}
	return false
}

func inCase(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	switch {
	case b:
		if a {
			return true
		}
		return false
	default:
		{
			if a {
				return true
			}
			return false
		}
	}
}

func commentInWrapper(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{ // why
		if a {
			return true
		}
	}
	return false
}

func commentAfterIf(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	{
		if a {
			return true
		}
		// why
	}
	return false
}

func commentInElse(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	} else { /* why */
	}
	return false
}

func commentInReturn(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	}
	{
		// why
		return false
	}
}

func commentDiag(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	}
	return false //@ diag(`x`)
}

func commentMentionsDiag(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return true
	}
	return false // see //@ diag
}

func negate0(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a {
		return false
	}
	return true
}

func negate1(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if f() {
		return false
	}
	return true
}

func negate2(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if !f() {
		return false
	}
	return true
}

func negate3(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if !(f()) {
		return false
	}
	return true
}

func negate4(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if m[0] {
		return false
	}
	return true
}

func negate5(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if *p {
		return false
	}
	return true
}

func negate6(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if (*p) {
		return false
	}
	return true
}

func negate7(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if v.b {
		return false
	}
	return true
}

func negate8(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if t.(bool) {
		return false
	}
	return true
}

func negate9(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if <-c {
		return false
	}
	return true
}

func negate10(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if !<-c {
		return false
	}
	return true
}

func negate11(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if func() bool { return a }() {
		return false
	}
	return true
}

func negate12(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if a == b {
		return false
	}
	return true
}

func negate13(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n != 1 {
		return false
	}
	return true
}

func negate14(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n < 1 {
		return false
	}
	return true
}

func negate15(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n <= 1 {
		return false
	}
	return true
}

func negate16(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n >= 1 {
		return false
	}
	return true
}

func negate17(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n > 1 {
		return false
	}
	return true
}

func negate18(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if len(s) > 0 {
		return false
	}
	return true
}

func negate19(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if cap(s) > (0) {
		return false
	}
	return true
}

func negate20(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if (len(s)) > 0 {
		return false
	}
	return true
}

func negate21(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if (len)(s) > 0 {
		return false
	}
	return true
}

func negate22(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if len(s) > 0x0 {
		return false
	}
	return true
}

func negate23(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if len(s) > +0 {
		return false
	}
	return true
}

func negate24(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if len(s) > Z {
		return false
	}
	return true
}

func negate25(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if len(s) > 1 {
		return false
	}
	return true
}

func negate26(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if copy(s, s) > 0 {
		return false
	}
	return true
}

func negate27(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if n > 0 {
		return false
	}
	return true
}

func negate28(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if ((n > 0)) {
		return false
	}
	return true
}

func negate29(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if !(a && b) {
		return false
	}
	return true
}

func negate30(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	if []bool{a}[0] {
		return false
	}
	return true
}

func negateShadowedLen(a, b bool, n int, s []int, p *bool, m []bool, v V, t any, c chan bool, f func() bool) bool {
	len := func([]int) int { return n }
	if len(s) > 0 {
		return false
	}
	return true
}
