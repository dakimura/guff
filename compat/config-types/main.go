// Command config-types prints the Go type of every key of golangci-lint's
// configuration, read off config.Config by reflection. guff checks a config
// against the result (crates/guff-lint/src/golangci-config-types.txt) before it
// decodes anything, because upstream refuses to start on a value that does not
// convert.
//
// Regenerate with ./compat/config-types/run.sh when the golangci-lint pin moves.
//
// One key per line, indented under the struct that declares it:
//
//	<name> <type>
//
// A struct is written `struct`, so `[]struct` and `map[string]struct` have their
// element's keys below them.
package main

import (
	"encoding"
	"fmt"
	"os"
	"reflect"
	"strings"
	"time"

	"github.com/golangci/golangci-lint/v2/pkg/config"
)

var textUnmarshaler = reflect.TypeFor[encoding.TextUnmarshaler]()

func main() {
	cfg := reflect.ValueOf(config.NewDefault()).Elem()
	noDefaultAny(cfg, "config")
	fields(cfg.Type(), 0, nil)
}

func fail(format string, args ...any) {
	fmt.Fprintf(os.Stderr, "config-types: "+format+"\n", args...)
	os.Exit(1)
}

// noDefaultAny fails on an `any` that already holds a value: mapstructure
// decodes into the type of that value, which the table cannot say.
func noDefaultAny(v reflect.Value, path string) {
	switch v.Kind() {
	case reflect.Interface:
		if !v.IsNil() {
			fail("%s has a default of type %s", path, v.Elem().Type())
		}
	case reflect.Struct:
		for i := range v.NumField() {
			noDefaultAny(v.Field(i), path+"."+v.Type().Field(i).Name)
		}
	case reflect.Slice:
		for i := range v.Len() {
			noDefaultAny(v.Index(i), fmt.Sprintf("%s[%d]", path, i))
		}
	case reflect.Pointer:
		if !v.IsNil() {
			noDefaultAny(v.Elem(), path)
		}
	}
	// The elements of a map are always decoded into a new value.
}

// fields prints the fields of t in the order decodeStructFromMap visits them:
// those of squashed structs come after t's own. `omitempty` is about encoding.
func fields(t reflect.Type, depth int, outer []reflect.Type) {
	for _, o := range outer {
		if o == t {
			fail("%s is recursive", t)
		}
	}
	outer = append(outer, t)

	for structs := []reflect.Type{t}; len(structs) > 0; structs = structs[1:] {
		for i := range structs[0].NumField() {
			f := structs[0].Field(i)
			name, opts, _ := strings.Cut(f.Tag.Get("mapstructure"), ",")
			switch {
			case opts == "squash":
				structs = append(structs, f.Type)
				continue
			case opts != "" && opts != "omitempty":
				fail("%s.%s: unknown option %q", t, f.Name, opts)
			case !f.IsExported():
				continue
			case name == "":
				name = f.Name
			}
			typ, elem := describe(f.Type)
			fmt.Println(strings.Repeat(" ", depth) + name + " " + typ)
			if elem != nil {
				fields(elem, depth+1, outer)
			}
		}
	}
}

// describe spells t and returns the struct at the end of it, if there is one.
func describe(t reflect.Type) (typ string, elem reflect.Type) {
	if t.Implements(textUnmarshaler) || reflect.PointerTo(t).Implements(textUnmarshaler) {
		fail("%s is a TextUnmarshaler", t)
	}
	if t == reflect.TypeFor[time.Duration]() {
		return "duration", nil
	}
	switch t.Kind() {
	case reflect.Pointer:
		typ, elem = describe(t.Elem())
		return "*" + typ, elem
	case reflect.Slice:
		// StringToSliceHookFunc compares with []string itself.
		if t.Elem().Kind() == reflect.String && t != reflect.TypeFor[[]string]() {
			fail("%s is a list of strings that is not []string", t)
		}
		typ, elem = describe(t.Elem())
		return "[]" + typ, elem
	case reflect.Map:
		if t.Key().Kind() != reflect.String {
			fail("%s is not keyed by strings", t)
		}
		typ, elem = describe(t.Elem())
		return "map[string]" + typ, elem
	case reflect.Struct:
		return "struct", t
	case reflect.Interface:
		return "any", nil
	case reflect.String, reflect.Bool, reflect.Int, reflect.Uint, reflect.Float64:
		// The name is part of the error message.
		if t.String() != t.Kind().String() {
			fail("%s: a named scalar type", t)
		}
		return t.Kind().String(), nil
	}
	fail("%s: no rule for this type", t)
	return "", nil
}
