// Package fulfillment ships paid orders.
package fulfillment

import (
	"fmt"

	"example.com/storefront/worker/store"
)

func labelURL(order store.Order) string {
	return fmt.Sprintf("https://labels.example.com/%s.pdf", order.ID)
}

// ShipPending prints a label for each paid order and marks it shipped.
func ShipPending(orders *store.Orders, api *API) (int, error) {
	paid, err := orders.Paid()
	if err != nil {
		return 0, err
	}
	shipped := 0
	for _, order := range paid {
		fmt.Println(InvoiceLine(order))
		if err := orders.SetLabel(order.ID, labelURL(order)); err != nil {
			return shipped, err
		}
		if err := api.MarkShipped(order.ID); err != nil {
			return shipped, err
		}
		shipped++
	}
	return shipped, nil
}
