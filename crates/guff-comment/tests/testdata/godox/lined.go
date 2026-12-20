package godox

// TODO: before any line directive.

//line generated.y:2
func g() {} // TODO: after a //line directive, reported on line 2

/*line other.y:3:9*/ func h() {} // FIXME: after a /*line*/ directive

// BUG: the directive moves this one too.
