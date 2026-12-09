package allowedcrossfile

// errRead is declared in a different file than where it is assigned and compared. The parser
// does not resolve identifiers across files, so this must be handled using type information.
var errRead error
