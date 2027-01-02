// Package a has misspellings for a dictionary changed by the settings.
package a

// In the dictionary, untouched by the settings: langauge, Langauge, LANGAUGE.

// Removed by ignore-rules, whatever the case: recieve, Recieve, RECIEVE.
// Only that key is removed, not the longer one: recieved.

// Added by extra-words: fobar, Fobar, FOBAR, but not foBar.
// The added key is looked up as a whole word: fobarr, xfobar.

// Added again with another correction, so neither is reported: seperate.
// Added again and removed by ignore-rules: occured.

// Added, but the dictionary's `normalis` comes first: normalisque.

// Regional: color, colour, Behaviour, behavior, normalise.

// F is documented.
func F() string {
	return "string langauge fobar recieve color colour"
}
