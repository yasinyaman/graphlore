//! Package manifests: the project's own packages, what each declares
//! (`depends_on`, with its line and context) and the files each includes.
//! One project per format.

use std::collections::BTreeSet;
use std::path::PathBuf;

use graphlore_engine::{build_graph, BuildOptions, BuildReport};
use serde_json::Value;

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("graphlore-manifests-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, text) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

struct Built {
    graph: Value,
    report: BuildReport,
}

impl Built {
    fn of(name: &str, files: &[(&str, &str)]) -> Built {
        let dir = project(name, files);
        let (graph, report) = build_graph(&BuildOptions::new(&dir)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        Built { graph, report }
    }

    fn node(&self, id: &str) -> &Value {
        self.graph["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == id)
            .unwrap_or_else(|| panic!("no node {id}: {:?}", self.ids()))
    }

    fn ids(&self) -> Vec<&str> {
        self.graph["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect()
    }

    /// `(source, target label, context, file:line)` of every `depends_on`.
    fn depends(&self) -> BTreeSet<(String, String, String, String)> {
        self.edges("depends_on")
            .into_iter()
            .map(|e| {
                let label = self.node(e["target"].as_str().unwrap())["label"].as_str().unwrap();
                (
                    e["source"].as_str().unwrap().to_string(),
                    label.to_string(),
                    e["context"].as_str().unwrap_or("").to_string(),
                    format!(
                        "{}:{}",
                        e["source_file"].as_str().unwrap(),
                        e["source_location"].as_str().unwrap().trim_start_matches('L')
                    ),
                )
            })
            .collect()
    }

    fn includes(&self) -> BTreeSet<(String, String)> {
        self.edges("includes")
            .into_iter()
            .map(|e| {
                (
                    e["source"].as_str().unwrap().to_string(),
                    e["target"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    }

    fn edges(&self, rel: &str) -> Vec<&Value> {
        self.graph["links"].as_array().unwrap().iter().filter(|e| e["relation"] == rel).collect()
    }
}

fn row(s: &str, t: &str, ctx: &str, at: &str) -> (String, String, String, String) {
    (s.into(), t.into(), ctx.into(), at.into())
}

#[test]
fn pyproject_declares_and_an_import_is_the_same_node() {
    let b = Built::of(
        "py",
        &[
            (
                "pyproject.toml",
                "[build-system]\nrequires = [\"hatchling\"]\n\n[project]\nname = \"demo-app\"\n\
                 dependencies = [\n  \"PyYAML>=6\",\n  \"requests[socks] ; python_version>'3.8'\",\n]\n\n\
                 [project.optional-dependencies]\nfast = [\"orjson\"]\n\n[dependency-groups]\ndev = [\"pytest\"]\n",
            ),
            ("demo/__init__.py", "import yaml\n\n\ndef load(s):\n    return yaml.safe_load(s)\n"),
        ],
    );
    let pkg = "package_pyproject_toml";
    assert_eq!(b.node(pkg)["label"], "demo-app");
    assert_eq!(b.node(pkg)["type"], "package");
    assert_eq!(b.node(pkg)["source_location"], "L5");
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(pkg, "hatchling", "build", "pyproject.toml:2"),
            row(pkg, "yaml", "runtime", "pyproject.toml:7"),
            row(pkg, "requests", "runtime", "pyproject.toml:8"),
            row(pkg, "orjson", "optional", "pyproject.toml:12"),
            row(pkg, "pytest", "dev", "pyproject.toml:15"),
        ])
    );
    // PyYAML is `import yaml`: the node the import made, not a second one
    let yaml: Vec<&Value> =
        b.graph["nodes"].as_array().unwrap().iter().filter(|n| n["label"] == "yaml").collect();
    assert_eq!(yaml.len(), 1);
    assert_eq!(yaml[0]["id"], "ext_py_yaml");
    assert!(b.edges("imports").iter().any(|e| e["target"] == "ext_py_yaml"));
    assert_eq!(b.includes(), BTreeSet::from([(pkg.into(), "demo_init".into())]));
    assert_eq!(b.report.manifests.packages, 1);
    assert_eq!(b.report.manifests.dependencies, 5);
    assert_eq!(b.report.manifests.declared_only, 4);
    // a package node joins its files' community; a dependency its package's
    let comm = |id: &str| b.node(id)["community"].clone();
    assert_eq!(comm(pkg), comm("demo_init"));
    assert_eq!(comm("ext_py_orjson"), comm(pkg));
}

#[test]
fn poetry_tables() {
    let b = Built::of(
        "poetry",
        &[(
            "pyproject.toml",
            "[tool.poetry]\nname = \"svc\"\n\n[tool.poetry.dependencies]\npython = \"^3.11\"\n\
             fastapi = \"^0.110\"\nuvloop = { version = \"*\", optional = true }\n\n\
             [tool.poetry.group.dev.dependencies]\nruff = \"*\"\n",
        )],
    );
    let pkg = "package_pyproject_toml";
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(pkg, "fastapi", "runtime", "pyproject.toml:6"),
            row(pkg, "uvloop", "optional", "pyproject.toml:7"),
            row(pkg, "ruff", "dev", "pyproject.toml:10"),
        ])
    );
}

#[test]
fn package_json_and_a_workspace_member() {
    let b = Built::of(
        "npm",
        &[
            (
                "package.json",
                "{\n  \"name\": \"web\",\n  \"dependencies\": {\n    \"express\": \"^4\",\n    \
                 \"@acme/lib\": \"workspace:*\"\n  },\n  \"devDependencies\": {\n    \"vitest\": \"1\"\n  },\n  \
                 \"peerDependencies\": {\n    \"react\": \"18\"\n  }\n}\n",
            ),
            ("index.js", "const express = require('express');\nmodule.exports = express;\n"),
            ("packages/lib/package.json", "{\n  \"name\": \"@acme/lib\"\n}\n"),
            ("packages/lib/index.js", "export const one = 1;\n"),
        ],
    );
    let root = "package_package_json";
    let lib = "package_packages_lib_package_json";
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(root, "express", "runtime", "package.json:4"),
            row(root, "@acme/lib", "runtime", "package.json:5"),
            row(root, "vitest", "dev", "package.json:8"),
            row(root, "react", "peer", "package.json:11"),
        ])
    );
    // the member is the project's own package, and each package its files
    assert!(b.edges("depends_on").iter().any(|e| e["target"] == lib));
    assert_eq!(
        b.includes(),
        BTreeSet::from([(root.into(), "index".into()), (lib.into(), "packages_lib_index".into()),])
    );
}

#[test]
fn cargo_toml() {
    let b = Built::of(
        "cargo",
        &[(
            "Cargo.toml",
            "[package]\nname = \"my-tool\"\n\n[dependencies]\nserde-json = \"1\"\n\
             tokio = { version = \"1\", optional = true }\nlocal = { path = \"../local\" }\n\n\
             [dependencies.regex]\nversion = \"1\"\n\n[dev-dependencies]\ninsta = \"1\"\n\n\
             [build-dependencies]\ncc = \"1\"\n\n[target.'cfg(unix)'.dependencies]\nlibc = \"0.2\"\n\n\
             [workspace.dependencies]\nanyhow = \"1\"\n",
        )],
    );
    let pkg = "package_cargo_toml";
    assert_eq!(b.node(pkg)["label"], "my-tool");
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(pkg, "serde_json", "runtime", "Cargo.toml:5"),
            row(pkg, "tokio", "optional", "Cargo.toml:6"),
            row(pkg, "local", "runtime", "Cargo.toml:7"),
            row(pkg, "regex", "runtime", "Cargo.toml:9"),
            row(pkg, "insta", "dev", "Cargo.toml:13"),
            row(pkg, "cc", "build", "Cargo.toml:16"),
            row(pkg, "libc", "runtime", "Cargo.toml:19"),
        ])
    );
}

#[test]
fn go_mod() {
    let b = Built::of(
        "go",
        &[
            (
                "go.mod",
                "module example.com/app\n\ngo 1.22\n\nrequire github.com/a/b v1.0.0\n\n\
                 require (\n\tgithub.com/c/d v0.1.0\n\tgolang.org/x/e v0.2.0 // indirect\n)\n",
            ),
            ("main.go", "package main\n\nimport \"github.com/c/d\"\n\nfunc main() { d.Run() }\n"),
        ],
    );
    let pkg = "package_go_mod";
    assert_eq!(b.node(pkg)["label"], "example.com/app");
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(pkg, "github.com/a/b", "runtime", "go.mod:5"),
            row(pkg, "github.com/c/d", "runtime", "go.mod:8"),
            row(pkg, "golang.org/x/e", "indirect", "go.mod:9"),
        ])
    );
    let imported = b
        .edges("imports")
        .iter()
        .chain(b.edges("imports_from").iter())
        .any(|e| b.edges("depends_on").iter().any(|d| d["target"] == e["target"]));
    assert!(imported, "the import of github.com/c/d is the declared node");
}

#[test]
fn pom_xml_and_gradle() {
    let b = Built::of(
        "jvm",
        &[
            (
                "pom.xml",
                "<project>\n  <parent>\n    <groupId>org.parent</groupId>\n    <artifactId>p</artifactId>\n  </parent>\n\
                 <artifactId>svc</artifactId>\n  <dependencyManagement>\n    <dependencies>\n      <dependency>\n\
                 <groupId>x</groupId><artifactId>managed</artifactId>\n      </dependency>\n    </dependencies>\n\
                 </dependencyManagement>\n  <dependencies>\n    <dependency>\n      <groupId>com.google.guava</groupId>\n\
                 <artifactId>guava</artifactId>\n    </dependency>\n    <dependency>\n      <groupId>junit</groupId>\n\
                 <artifactId>junit</artifactId>\n      <scope>test</scope>\n    </dependency>\n    <dependency>\n\
                 <groupId>${g}</groupId>\n      <artifactId>prop</artifactId>\n    </dependency>\n  </dependencies>\n</project>\n",
            ),
            (
                "lib/build.gradle.kts",
                "dependencies {\n    implementation(\"org.slf4j:slf4j-api:2.0.9\")\n    \
                 testImplementation(\"org.junit.jupiter:junit-jupiter:5.10.0\")\n    \
                 implementation(libs.kotlinx.coroutines)\n}\n",
            ),
        ],
    );
    let pom = "package_pom_xml";
    let gradle = "package_lib_build_gradle_kts";
    assert_eq!(b.node(pom)["label"], "org.parent:svc");
    assert_eq!(b.node(gradle)["label"], "lib");
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(pom, "com.google.guava:guava", "runtime", "pom.xml:15"),
            row(pom, "junit:junit", "dev", "pom.xml:19"),
            row(gradle, "org.slf4j:slf4j-api", "runtime", "lib/build.gradle.kts:2"),
            row(gradle, "org.junit.jupiter:junit-jupiter", "dev", "lib/build.gradle.kts:3"),
        ])
    );
    assert_eq!(
        b.report.manifests.not_read,
        [
            "lib/build.gradle.kts: 1 dependencies from a version catalog",
            "pom.xml: 1 dependencies named by a property",
        ]
    );
}

#[test]
fn csproj_packages_and_project_references() {
    let b = Built::of(
        "dotnet",
        &[
            (
                "src/App/App.csproj",
                "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <ItemGroup>\n    \
                 <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0.3\" />\n    \
                 <PackageReference Include=\"StyleCop.Analyzers\" Version=\"1\" PrivateAssets=\"all\" />\n    \
                 <ProjectReference Include=\"..\\Core\\Core.csproj\" />\n  </ItemGroup>\n</Project>\n",
            ),
            ("src/Core/Core.csproj", "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n"),
        ],
    );
    let app = "package_src_app_app_csproj";
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(app, "Newtonsoft.Json", "runtime", "src/App/App.csproj:3"),
            row(app, "StyleCop.Analyzers", "dev", "src/App/App.csproj:4"),
            row(app, "Core", "runtime", "src/App/App.csproj:5"),
        ])
    );
}

#[test]
fn gemfile_gemspec_and_composer() {
    let b = Built::of(
        "gems",
        &[
            (
                "Gemfile",
                "source 'https://rubygems.org'\n\ngem 'rails', '~> 7.1'\n\ngroup :development, :test do\n  \
                 gem 'rspec'\nend\n\ngem \"puma\" # server\n",
            ),
            (
                "tool.gemspec",
                "Gem::Specification.new do |spec|\n  spec.name = \"tool\"\n  \
                 spec.add_dependency \"thor\"\n  spec.add_development_dependency \"rake\"\nend\n",
            ),
            (
                "web/composer.json",
                "{\n  \"name\": \"acme/web\",\n  \"require\": {\n    \"php\": \">=8.1\",\n    \
                 \"ext-json\": \"*\",\n    \"monolog/monolog\": \"^3\"\n  },\n  \"require-dev\": {\n    \
                 \"phpunit/phpunit\": \"^10\"\n  }\n}\n",
            ),
        ],
    );
    let gemfile = "package_gemfile";
    let spec = "package_tool_gemspec";
    let composer = "package_web_composer_json";
    assert_eq!(
        b.depends(),
        BTreeSet::from([
            row(gemfile, "rails", "runtime", "Gemfile:3"),
            row(gemfile, "rspec", "dev", "Gemfile:6"),
            row(gemfile, "puma", "runtime", "Gemfile:9"),
            row(spec, "thor", "runtime", "tool.gemspec:3"),
            row(spec, "rake", "dev", "tool.gemspec:4"),
            row(composer, "monolog/monolog", "runtime", "web/composer.json:6"),
            row(composer, "phpunit/phpunit", "dev", "web/composer.json:9"),
        ])
    );
}

#[test]
fn setup_py_is_counted_not_run() {
    let b = Built::of(
        "setup",
        &[("setup.py", "from setuptools import setup\nsetup(install_requires=['x'])\n")],
    );
    assert!(b.edges("depends_on").is_empty());
    assert_eq!(
        b.report.manifests.not_read,
        ["setup.py: install_requires (not read: setup.py is a program)"]
    );
}
