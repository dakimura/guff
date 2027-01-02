// Eight keys on one tag: all the findings are at one position, so the order is
// that of the settings, extended rules first and each table by key.
package order

type payload struct {
	Field string `k7:"BadName" k6:"BadName" k5:"BadName" k4:"BadName" k3:"BadName" k2:"BadName" k1:"BadName" k0:"BadName"`
}
