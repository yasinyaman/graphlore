// Package store reads and writes the orders table the API owns.
package store

import "database/sql"

// Order is the part of an order the worker needs.
type Order struct {
	ID         string
	TotalCents int64
	Currency   string
}

// Orders is the worker's view of the orders table.
type Orders struct {
	db *sql.DB
}

func NewOrders(db *sql.DB) *Orders {
	return &Orders{db: db}
}

// Paid lists the orders waiting for a label.
func (o *Orders) Paid() ([]Order, error) {
	rows, err := o.db.Query("SELECT id, total_cents, currency FROM orders WHERE status = 'paid' AND label_url IS NULL")
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var paid []Order
	for rows.Next() {
		var order Order
		if err := rows.Scan(&order.ID, &order.TotalCents, &order.Currency); err != nil {
			return nil, err
		}
		paid = append(paid, order)
	}
	return paid, rows.Err()
}

// SetLabel records where an order's shipping label is.
func (o *Orders) SetLabel(id string, labelURL string) error {
	_, err := o.db.Exec("UPDATE orders SET label_url = ? WHERE id = ?", labelURL, id)
	return err
}
