package fulfillment

import (
	"fmt"
	"os"
	"strconv"

	"example.com/storefront/worker/store"
)

// taxRate reads the same variable as the API's pricing: change one, check the other.
func taxRate() float64 {
	rate, err := strconv.ParseFloat(os.Getenv("STOREFRONT_TAX_RATE"), 64)
	if err != nil {
		return 0.20
	}
	return rate
}

// InvoiceLine is the text printed under the address on a label.
func InvoiceLine(order store.Order) string {
	net := float64(order.TotalCents) / (1 + taxRate())
	tax := float64(order.TotalCents) - net
	return fmt.Sprintf("%s: %.2f %s (incl. %.2f tax)", order.ID, float64(order.TotalCents)/100, order.Currency, tax/100)
}
