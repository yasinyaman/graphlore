# graphlore served over HTTP (streamable-http) for remote MCP clients.
# How to run it, and the settings it needs: docs/configuration.md, "Docker".
#
# graphlore is installed from this checkout; the native engine comes as its
# prebuilt wheel from PyPI, so no Rust toolchain enters the image.
FROM python:3.12-slim

# git: the engine asks git which files a repository tracks, and the freshness
# tools read its history. The project is mounted from the host, owned by
# another uid than the server's, which git refuses unless told otherwise.
RUN apt-get update \
 && apt-get install -y --no-install-recommends git \
 && rm -rf /var/lib/apt/lists/* \
 && git config --system --add safe.directory '*'

# remote: OAuth (GRAPHLORE_AUTH_ISSUER). uvicorn comes with mcp.
COPY pyproject.toml README.md LICENSE /tmp/graphlore/
COPY src /tmp/graphlore/src
RUN pip install --no-cache-dir "/tmp/graphlore[remote]" && rm -rf /tmp/graphlore

# graphlore-out/ is the server's: a named volume mounted there starts out
# owned by it.
RUN useradd --create-home --uid 10001 graphlore \
 && mkdir -p /project/graphlore-out \
 && chown graphlore:graphlore /project/graphlore-out
USER graphlore

# The project is mounted at /project (read-only is enough: a build writes only
# graphlore-out/, mounted writable over it). An HTTP transport confines every
# path to the project (GRAPHLORE_RESTRICT_PATHS). GRAPHLORE_REQUIRE_AUTH makes
# the server refuse to start on 0.0.0.0 with neither GRAPHLORE_API_KEY nor
# OAuth set.
ENV GRAPHLORE_TRANSPORT=streamable-http \
    GRAPHLORE_HOST=0.0.0.0 \
    GRAPHLORE_PORT=8000 \
    GRAPHLORE_PROJECT_DIR=/project \
    GRAPHLORE_REQUIRE_AUTH=1 \
    PYTHONUNBUFFERED=1
WORKDIR /project
EXPOSE 8000
ENTRYPOINT ["graphlore"]
