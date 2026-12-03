# Storefront architecture

Three programs share one database and one HTTP API.

## API

A FastAPI application (`api/app.py`) in three layers: routes call services,
services call repositories, and only repositories talk to SQLite.

### Pricing

`pricing.quote` prices a cart: `pricing.subtotal`, minus `apply_discount`, plus
`add_tax`. Unit prices are remembered in `PRICE_CACHE` after the first lookup.

### Checkout

`place_order` reserves the stock, prices the cart, stores the order through
`OrderRepository.save` and sends the confirmation. `cancel_order` gives the
stock back.

### Fulfillment

`fulfillment.ship` marks a paid order as shipped and tells the customer.

## Web

The browser client. `CheckoutPage` shows the totals from `requestQuote` and
places the order with `submitOrder`.

## Worker

A Go program that prints a shipping label for every paid order
(`ShipPending`) and asks the API to ship it (`MarkShipped`).
