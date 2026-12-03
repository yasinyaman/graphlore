"""Process-wide caches. Whoever writes here changes what every reader sees."""

# sku -> unit price in cents, filled on first read by the pricing service.
PRICE_CACHE: dict[str, int] = {}
