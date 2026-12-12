#!/usr/bin/env bash
# Install the compared tools at the pinned versions, clone the pinned
# repositories and make their SCIP ground truth, all under $COMPETITORS_WORK
# (default /tmp/graphlore-competitors). Needs: uv, node/npm, go, a Rust
# toolchain with rust-analyzer, Java + Maven (gson), git. graphlore itself and
# graphlore-engine must be importable by the python that runs the scripts
# (or set GRAPHLORE_PYTHON).
#
#   bash setup.sh            # tools + repos + truth
#   bash setup.sh tools      # one step: tools | repos | truth
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
W="${COMPETITORS_WORK:-/tmp/graphlore-competitors}"
mkdir -p "$W"
step="${1:-all}"

tools() {
  for p in graphifyy==0.9.129 code-review-graph==2.4.0 repowise==0.64.1; do
    name="${p%%==*}"
    [ -x "$W/v-$name/bin/python" ] || uv venv -q -p 3.12 "$W/v-$name"
    VIRTUAL_ENV="$W/v-$name" uv pip install -q "$p"
  done
  mkdir -p "$W/npm" "$W/cbm"
  (cd "$W/npm" && [ -f package.json ] || npm init -y >/dev/null)
  (cd "$W/npm" && npm i --no-audit --no-fund gitnexus@1.6.12 @colbymchenry/codegraph@1.6.7)
  # its postinstall downloads the verified native binary from the project's GitHub release
  (cd "$W/cbm" && [ -f package.json ] || npm init -y >/dev/null)
  (cd "$W/cbm" && npm i --no-audit --no-fund codebase-memory-mcp@0.13.0)
}

repos() {
  mkdir -p "$W/repos"
  python3 - "$HERE/repos.json" "$W/repos" <<'EOF'
import json, subprocess, sys
from pathlib import Path
for r in json.load(open(sys.argv[1]))["repos"]:
    d = Path(sys.argv[2]) / r["key"]
    if d.exists():
        continue
    subprocess.run(["git", "init", "-q", str(d)], check=True)
    subprocess.run(["git", "-C", str(d), "fetch", "-q", "--depth", "1", r["url"], r["sha"]], check=True)
    subprocess.run(["git", "-C", str(d), "checkout", "-q", "FETCH_HEAD"], check=True)
    print(r["key"], r["sha"][:10])
EOF
}

truth() {
  # a separate copy per repository: index.scip never sits where a tool reads
  mkdir -p "$W/truth"
  for k in httpx got cobra ripgrep gson marshmallow tomlkit ky zustand viper urfave-cli fd; do
    [ -d "$W/truth/$k" ] || cp -r "$W/repos/$k" "$W/truth/$k"
  done
  GOBIN="$W/gobin" go install github.com/scip-code/scip-go/cmd/scip-go@latest \
    || GOBIN="$W/gobin" go install github.com/sourcegraph/scip-go/cmd/scip-go@latest
  echo '{"extraPaths": ["src"]}' > "$W/truth/marshmallow/pyrightconfig.json"
  for k in httpx marshmallow tomlkit; do
    (cd "$W/truth/$k" && npx -y @sourcegraph/scip-python@latest index . --project-name "$k" --output index.scip)
  done
  for k in got ky zustand; do
    (cd "$W/truth/$k" && npm i --ignore-scripts --no-audit --no-fund \
      && npx -y @sourcegraph/scip-typescript@latest index --output index.scip)
  done
  for k in cobra viper urfave-cli; do (cd "$W/truth/$k" && "$W/gobin/scip-go" --output index.scip); done
  for k in ripgrep fd; do (cd "$W/truth/$k" && rust-analyzer scip . --output index.scip); done
  # scip-java from Maven Central; the gson module only (test-shrinker needs a
  # Google Maven artifact), with warnings not failing the build of the copy
  mkdir -p "$W/scipjava"
  cat > "$W/scipjava/pom.xml" <<'EOF'
<project xmlns="http://maven.apache.org/POM/4.0.0"><modelVersion>4.0.0</modelVersion>
<groupId>x</groupId><artifactId>x</artifactId><version>1</version>
<dependencies><dependency><groupId>com.sourcegraph</groupId><artifactId>scip-java_2.13</artifactId>
<version>0.12.3</version></dependency></dependencies></project>
EOF
  (cd "$W/scipjava" && mvn -q dependency:build-classpath -Dmdep.outputFile=cp.txt)
  sed -i 's#<failOnWarning>true</failOnWarning>#<failOnWarning>false</failOnWarning>#; s#<failOnWarnings>true</failOnWarnings>#<failOnWarnings>false</failOnWarnings>#' \
    "$W/truth/gson/pom.xml"
  (cd "$W/truth/gson" && java -Xmx3g -cp "$(cat "$W/scipjava/cp.txt")" com.sourcegraph.scip_java.ScipJava \
    index --output index.scip -- clean verify -DskipTests -Dmaven.javadoc.skip=true -pl gson -am)
  (cd "$HERE" && python3 truth.py httpx got cobra ripgrep gson marshmallow tomlkit ky zustand viper urfave-cli fd)
}

case "$step" in
  tools) tools ;;
  repos) repos ;;
  truth) truth ;;
  all) tools; repos; truth ;;
  *) echo "usage: setup.sh [tools|repos|truth]"; exit 2 ;;
esac
