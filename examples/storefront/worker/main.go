// The fulfillment worker: prints a label for every paid order and asks the
// API to ship it.
package main

import (
	"database/sql"
	"log"
	"os"
	"time"

	"example.com/storefront/worker/fulfillment"
	"example.com/storefront/worker/store"
)

func main() {
	db, err := sql.Open("sqlite3", os.Getenv("STOREFRONT_DB_PATH"))
	if err != nil {
		log.Fatal(err)
	}
	orders := store.NewOrders(db)
	api := fulfillment.NewAPI(os.Getenv("STOREFRONT_API_URL"))
	for {
		shipped, err := fulfillment.ShipPending(orders, api)
		if err != nil {
			log.Printf("shipping failed: %v", err)
		}
		log.Printf("shipped %d orders", shipped)
		time.Sleep(time.Minute)
	}
}
