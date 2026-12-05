package fulfillment

import (
	"fmt"
	"net/http"
)

// API is the worker's client of the Storefront API.
type API struct {
	baseURL string
	client  *http.Client
}

func NewAPI(baseURL string) *API {
	return &API{baseURL: baseURL, client: http.DefaultClient}
}

// MarkShipped asks the API to ship an order, which also tells the customer.
func (a *API) MarkShipped(orderID string) error {
	request, err := http.NewRequest(http.MethodPost, a.baseURL+"/api/v1/orders/"+orderID+"/ship", nil)
	if err != nil {
		return err
	}
	response, err := a.client.Do(request)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return fmt.Errorf("ship %s: %s", orderID, response.Status)
	}
	return nil
}
