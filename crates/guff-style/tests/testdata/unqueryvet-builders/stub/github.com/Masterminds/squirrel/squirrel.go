// Package squirrel has the names of github.com/Masterminds/squirrel the check looks at.
package squirrel

type SelectBuilder struct{}

type StatementBuilderType struct{}

var StatementBuilder StatementBuilderType

func Select(columns ...string) SelectBuilder                           { return SelectBuilder{} }
func (StatementBuilderType) Select(columns ...string) SelectBuilder    { return SelectBuilder{} }
func (b SelectBuilder) Select(columns ...string) SelectBuilder         { return b }
func (b SelectBuilder) Columns(columns ...string) SelectBuilder        { return b }
func (b SelectBuilder) Column(column any, args ...any) SelectBuilder   { return b }
func (b SelectBuilder) From(from string) SelectBuilder                 { return b }
func (b SelectBuilder) Where(pred any, args ...any) SelectBuilder      { return b }
func (b SelectBuilder) LeftJoin(join string, rest ...any) SelectBuilder { return b }
func (b SelectBuilder) Limit(n uint64) SelectBuilder                   { return b }
