# Storefront: a sample application for graphlore

A small online shop in three languages, written to be asked questions about:

| Part | Language | What it is |
|---|---|---|
| `api/` | Python (FastAPI) | catalog, pricing, checkout and fulfillment, in routes → services → repositories |
| `web/` | TypeScript | the browser client: catalog, cart, checkout page |
| `worker/` | Go | prints shipping labels for paid orders and asks the API to ship them |
| `docs/` | Markdown | the architecture, naming the code it describes |

The three programs never import each other. They meet in an HTTP API, a
database table, an environment variable and an event bus: the places a parser
sees nothing and a change breaks something. That is what the application is
for, and **[TOUR.md](TOUR.md)** is graphlore's answers about it: 16 steps, each
a real tool reply with what it cost.

![A node's neighbourhood in graph.html](graph.png)

The application's `graph.html` is online, to click through without installing
anything: [the demo on GitHub Pages](https://yasinyaman.github.io/graphlore/viewer/demo.html).

## Run the tour

```bash
pip install graphlore
```

```bash
python examples/storefront/tour.py --workdir /tmp/storefront
```

It copies the application to the working directory, makes it a git repository,
builds the graph and prints the tour; then open
`/tmp/storefront/graphlore-out/graph.html`. Nothing reaches the network. The
script exits 1 when a reply no longer contains what its step claims, and
`tests/test_engine.py` runs it, so the tour is also a test.

## Ask your own agent

Point graphlore at the application and ask in your own words:

```bash
GRAPHLORE_PROJECT_DIR=examples/storefront GRAPHLORE_TOOLSET=full graphlore
```

- *What breaks if I change `apply_discount`?*
- *How does a click on Pay reach the database?*
- *Which endpoints does nothing in this repository call?*
- *Which functions share state without calling each other?*
- *Is there dead code that keeps an import cycle alive?*

## What is in it to find

Nothing here is marked in the code: graphlore finds it or it does not.

| What | Where | Tool |
|---|---|---|
| A change in Python that reaches TypeScript through an HTTP route | `pricing.apply_discount` → `POST /api/v1/orders/quote` → `requestQuote` → `CheckoutPage` | `graphlore_impact`, `graphlore_path` |
| Routes with a prefix joined across files, and who requests each | `api/app.py`, `api/routes/`, `web/src/api/client.ts`, `worker/fulfillment/api.go` | `graphlore_routes` |
| A table one program writes and another reads | `orders`: `OrderRepository.save` (Python), `Orders.Paid` (Go) | `graphlore_surprises` |
| Two functions that meet only in a module variable | `PRICE_CACHE`: `catalog.change_price`, `pricing.unit_price` | `graphlore_surprises`, `graphlore_impact(shared_state=True)` |
| An event that joins two files with no import between them | `cart:changed`: `Cart` emits, `mountCartBadge` listens | `graphlore_surprises` |
| A setting two languages read | `STOREFRONT_TAX_RATE`: `config.tax_rate`, `fulfillment.taxRate` | `graphlore_neighbors` |
| A runtime import cycle and a deferred one | `checkout` ↔ `inventory`; `notifications` → `checkout` inside a function | `graphlore_cycles` |
| An import that breaks the layer rules | `api/routes/health.py` imports `repositories.db` (`.graphlore-layers.json`) | `graphlore_layers` |
| Dead code | `api/legacy/csv_export.py`, `pricing.legacy_round`, `fetchProduct`, … | `graphlore_unreferenced` |
| The same function twice, and once more in another language | `format_money` ×2 (Python), `formatMoney` (TypeScript) | `graphlore_duplication_scan`, `graphlore_same_names` |
| Documentation that names code | `docs/architecture.md` headings → the definitions under them | `graphlore_impact` (it lists the section to update) |
| A pull request that closes an import cycle, breaks a layer and has no test | written by the tour in its working copy | `graphlore review --fail-on cycle,layer,untested` |

## Limits

The application is some forty small files, so every token saving here is small beside what
[the benchmarks](../../docs/benchmark.md) measure on real repositories; the
tour's point is which questions get an answer at all. The code is written to
be read, not deployed: there is no schema migration, no authentication and no
build for the web client.
