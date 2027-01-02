//go:build linux && amd64 && !someveryveryverylongbuildtagname && !anotherverylongname

// Package shapes has one line of every kind that golines breaks, or leaves.
package shapes

import (
	aliased "example.com/some/very/long/import/path/that/cannot/be/broken/at/all"
	"fmt" // a comment
)

const longConstant, otherConstant = "aaaaaaaaaaaaaaaaaaaaaaaaaa", "bbbbbbbbbbbbbbbbbbbbbbbbbb"

var longVariable = combine(
	"first argument here",
	"second argument here",
	"third",
) // trailing

var (
	inGroup = map[string]int{
		"alpha":   1,
		"beta":    2,
		"gamma":   3,
		"delta":   4,
		"epsilon": 5,
	}

	// Documented.
	other = []string{
		"alpha",
		"beta",
		"gamma",
		"delta",
		"epsilon",
		"zeta",
		"eta",
		"theta",
	}
)

type Service interface {
	Do(
		ctx Context,
		firstArgument string,
		secondArgument int,
		thirdArgument bool,
	) (int, error)
	Short(a int)
}

type handler func(ctx Context, firstArgument string, secondArgument int, third bool) error

func declared(
	ctx Context,
	firstArgument string,
	secondArgument int,
	third bool,
) error {
	return fmt.Errorf(
		"something went wrong with %s and %d: %v",
		firstArgument,
		secondArgument,
		third,
	)
}

func (s *server) method(ctx Context, inline interface {
	Do(first, second, third string) error
}) {
}

func generic[K comparable, V int | string | float64](
	values map[K]V,
	extra ...V,
) (result V) {
	return convert[K, V](
		values,
		extra...).with("something long enough to break").
		value
}

func results(
	a int,
) (firstResult string, secondResult map[string]interface{}, err error) {
	return "some first result string", map[string]interface{}{
		"key": "value",
	}, nil
}

func statements(ctx Context) {
	client.Users().
		List(ctx).
		Where("name = something").
		OrderBy("created_at").
		Limit(100).
		Do()
	value := client.Users().
		List(ctx, firstLongArgument, secondLongArgument).
		Do(third, fourth)
	first, second := computeSomething(
		firstLongArgument,
	), computeSomethingElse(
		secondLongArgument,
	)
	outer(
		inner(firstLongArgument, secondLongArgument),
		another(thirdLongArgument, fourth),
		5,
	)
	combine(
		"a", /* inside */
		"bbbbbbbbbbbbbbbbbbbbbbbb",
		"cccccccccccccccccccccccc",
		"d",
	) // after
	defer cleanup(
		"some resource",
		func() { fmt.Println("done with it") },
		withTimeout(5),
	)
	go worker(
		ctx,
		"some worker name",
		configuration{retries: 3, timeout: 10},
		results,
	)

	if firstCondition(value) && secondCondition(value) ||
		thirdCondition(value) && !fourthOne {
		return
	} else if result, err := computeSomething(
		firstLongArgument,
		second,
	); err != nil &&
		result {
		return
	}
	if firstLongCondition &&
		secondLongCondition(
			value,
		) && thirdLongCondition(value, second) && fourthLongCondition {
		return
	}
	for index := computeStart(firstLongArgument); index < computeEnd(secondLongArgument); index++ {
	}
	for _, item := range collectAllTheItems(ctx, firstLongArgument, secondLongArgument, "x") {
		channel <- message{text: "a long message text here", sender: "someone", number: item}
	}
	switch computeSomething(
		firstLongArgument,
		secondLongArgument,
		"third argument",
		value,
	) {
	case "first long case value",
		"second long case value",
		"third long case value",
		"fourth":
	default:
	}
	switch typed := value.(type) {
	case map[string]interface{},
		[]map[string]interface{},
		*someVeryLongTypeName,
		func() error:
		_ = typed
	}
	select {
	case received := <-computeChannel(firstLongArgument, secondLongArgument, "third argument"):
		_ = received
	}
label:
	labeledCall("first long argument", "second long argument", "third long argument", label)
	callback(
		func(ctx Context, firstArgument string) error { return process(ctx, firstArgument) },
	)
	config := Config{
		Name:   "some name",
		Nested: Nested{First: 1, Second: 2},
		List:   []int{1, 2},
	}
	_ = &Config{
		Name:    "some name",
		Handler: func() { fmt.Println("x") },
		Timeout: 10 * second,
	}
	_ = "a string literal that is much too long for the line but that golines does not split up"
	_ = firstLongArgument[computeIndex(secondLongArgument)].(someVeryLongTypeName).field.other
	_ = (firstLongOperand + secondLongOperand) * computeSomething(
		firstLongArgument,
		"second",
	)
	_ = !computeSomething(
		"first long argument",
		"second long argument",
		"third argument",
	)
	local := struct{ A, B string }{
		A: "some long value for the field",
		B: "another long value",
	}
	// A comment that is much too long for the line, and is left alone unless it is asked for by the settings.
	// Its second line is too long as well, so the two of them make up one paragraph when wrapped.
	// Short.
	/* A block comment that is much too long for the line, which is always left alone by golines. */
	//nolint:errcheck // a directive that is much too long for the line is left alone in any case
	use(config, local, raw(`
	a raw string with a line that is much too long but that cannot be broken in any way at all
	`), "last")
}

type Tagged struct {
	ID        int    `json:"id"                  yaml:"id"   db:"identifier"`
	LongName  string `json:"long_name,omitempty" yaml:"long"`
	aliased.T `                                  yaml:"t"`
}
