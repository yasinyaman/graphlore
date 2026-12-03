"""The SQLite connection every repository shares."""
import sqlite3

from .. import config


def connect() -> sqlite3.Connection:
    connection = sqlite3.connect(config.database_path())
    connection.row_factory = sqlite3.Row
    return connection
