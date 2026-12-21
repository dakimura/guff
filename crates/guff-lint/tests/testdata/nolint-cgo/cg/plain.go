package cg

// Plain is a long line that is far too long for the limit set here. //nolint:lll
func Plain() {}

func PlainLong() string { return "a string literal long enough to exceed" } //nolint:lll

func PlainUnused() {} //nolint:lll // unused plain
