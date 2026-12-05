"""The FastAPI application: every router is mounted here."""
from fastapi import FastAPI

from .routes import catalog, health, orders

app = FastAPI(title="Storefront")
app.include_router(catalog.router, prefix="/api/v1")
app.include_router(orders.router, prefix="/api/v1")
app.include_router(health.router)
