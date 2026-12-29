package ui

import (
	"embed"
	"testing"
)

//go:embed tdist/*
var testFS embed.FS

// TODO: note in a test that embeds
func TestEmbed(t *testing.T) { t.Log(testFS) }
