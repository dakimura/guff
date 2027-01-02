package ui_test

import (
	"embed"
	"testing"
)

//go:embed tdist/*
var testFS embed.FS

// TODO: note in an external test that embeds
func TestExternal(t *testing.T) { t.Log(testFS) }
