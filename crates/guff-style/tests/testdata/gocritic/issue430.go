package gocritic

import "regexp"

type issue430Ints []int
type issue430Alias = []int

func issue430BadRegexp() {
	// Silent: the low bound is a letter (category L), in any script.
	regexp.MustCompile(`[ぁ-ん]`)
	regexp.MustCompile(`[а-я]`)
	regexp.MustCompile(`[à-ü]`)
	regexp.MustCompile(`[ー-ヿ]`)
	regexp.MustCompile(`[一-龥]`)

	// Reported: alphabetic but not letters, and digits other than 0-9.
	regexp.MustCompile(`[Ⅰ-Ⅹ]`)
	regexp.MustCompile(`[Ⓐ-Ⓩ]`)
	regexp.MustCompile(`[٠-٩]`)
	regexp.MustCompile(`[①-⑨]`)
	regexp.MustCompile(`[、-〜]`)
	regexp.MustCompile(`[!-_]`)
}

func issue430RangeAppendAll(held []int) {
	nilp := []int(nil)
	for range held {
		// Silent: a slice literal, or `[]T(nil)`.
		_ = append([]int(nil), held...)
		_ = append([]int{}, held...)
		_ = append(issue430Ints{}, held...)

		// Reported: everything else, however close.
		_ = append(([]int)(nil), held...)
		_ = append(([]int(nil)), held...)
		_ = append([]int((nil)), held...)
		_ = append(issue430Ints(nil), held...)
		_ = append(issue430Alias(nil), held...)
		_ = append([]int(nilp), held...)
		_ = append(nilp, held...)
	}
}

func issue430ShadowedNil(held []int) {
	var nil []int
	for range held {
		// Reported: this nil is a variable.
		_ = append([]int(nil), held...)
	}
}
