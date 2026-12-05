"""Liveness probe."""
from fastapi import APIRouter

# A route reaching past the services into storage: the layer rules in
# .graphlore-layers.json forbid it.
from ..repositories import db

router = APIRouter()


@router.get("/healthz")
def healthz():
    db.connect().execute("SELECT 1")
    return {"status": "ok"}
