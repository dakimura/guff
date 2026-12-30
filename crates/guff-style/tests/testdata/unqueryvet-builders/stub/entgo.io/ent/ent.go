// Package ent has the names of entgo.io/ent the check looks at.
package ent

type Client struct{}

type Query struct{}

func (c *Client) Query() *Query              { return nil }
func (q *Query) Where(ps ...any) *Query      { return q }
func (q *Query) Select(fields ...string) *Query { return q }
func (q *Query) All(ctx any) *Query          { return q }
func (q *Query) Only(ctx any) *Query         { return q }
func (q *Query) Query() *Query               { return q }
