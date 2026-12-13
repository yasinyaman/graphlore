//! Single-file components (`component.rs`): a Vue, Svelte or Astro file is
//! read through its scripts, is a definition named after the file and the
//! default export of its module, and its template's components are
//! references to what its script imports.

use std::collections::BTreeSet;

use graphlore_engine::{build_graph, BuildOptions};
use serde_json::Value;

fn build(name: &str, files: &[(&str, &str)]) -> Value {
    let dir =
        std::env::temp_dir().join(format!("graphlore-component-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, text) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let (graph, _report) = build_graph(&BuildOptions::new(&dir)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    graph
}

fn node<'g>(graph: &'g Value, id: &str) -> &'g Value {
    graph["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| {
        let ids: Vec<&str> =
            graph["nodes"].as_array().unwrap().iter().filter_map(|n| n["id"].as_str()).collect();
        panic!("no node {id}: {ids:?}")
    })
}

/// `(source, target, relation, context, line)` of the edges between code.
fn edges(graph: &Value) -> BTreeSet<(String, String, String, String, String)> {
    graph["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| !matches!(e["relation"].as_str(), Some("contains" | "method" | "defines")))
        .map(|e| {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
            (s("source"), s("target"), s("relation"), s("context"), s("source_location"))
        })
        .collect()
}

#[test]
fn a_vue_component_uses_what_its_script_imports() {
    let g = build(
        "vue",
        &[
            (
                "src/App.vue",
                "<template>\n  <div>\n    <user-card :user=\"u\" />\n    <UserCard />\n    <router-view />\n  </div>\n</template>\n\n<script setup lang=\"ts\">\nimport UserCard from './components/UserCard.vue'\nimport { load } from './api'\n\nconst u = load(1)\n</script>\n\n<style scoped>\n.a { color: red }\n</style>\n",
            ),
            (
                "src/components/UserCard.vue",
                "<template><p>{{ name }}</p></template>\n<script>\nexport default {\n  props: ['user'],\n}\n</script>\n",
            ),
            ("src/api.ts", "export function load(id: number) {\n  return { id }\n}\n"),
        ],
    );
    let app = node(&g, "src_app_app");
    assert_eq!(app["label"], "App");
    assert_eq!(app["source_location"], "L1-L18");
    assert_eq!(app["language"], "typescript");
    let card = node(&g, "src_components_usercard_usercard");
    assert_eq!(card["language"], "javascript");
    let e = edges(&g);
    // a default import of the file is an edge to the file, as any JS
    // default import is; its binding is the component
    assert!(
        e.iter()
            .any(|x| x.0 == "src_app" && x.1 == "src_components_usercard" && x.2 == "imports_from"),
        "{e:#?}"
    );
    // both spellings of the tag reach the component, one edge from the
    // component (the first line); `<router-view>` is imported by no script
    // here and names nothing
    let used: Vec<_> = e
        .iter()
        .filter(|x| x.0 == "src_app_app" && x.3 == "template")
        .map(|x| (x.1.as_str(), x.2.as_str(), x.4.as_str()))
        .collect();
    assert_eq!(used, vec![(card["id"].as_str().unwrap(), "calls", "L3")]);
    // the script's own calls, at the file's own lines
    assert!(e.iter().any(|x| x.1 == "src_api_load" && x.2 == "calls" && x.4 == "L13"), "{e:#?}");
}

#[test]
fn svelte_and_astro_components_are_read_the_same_way() {
    let g = build(
        "svelte-astro",
        &[
            (
                "src/routes/+page.svelte",
                "<script context=\"module\">\n  export const prerender = true\n</script>\n<script lang=\"ts\">\n  import Card from '$lib/Card.svelte'\n  import Card2 from '../lib/Card.svelte'\n  export let data\n</script>\n\n<!-- <Card /> in a comment -->\n<Card2 title={data.title} />\n<svelte:head><title>x</title></svelte:head>\n",
            ),
            ("src/lib/Card.svelte", "<script>\n  export let title\n</script>\n<h1>{title}</h1>\n"),
            (
                "src/pages/index.astro",
                "---\nimport Layout from '../layouts/Layout.astro';\nconst title: string = 'Home';\n---\n<Layout title={title}>\n  <h1>{title}</h1>\n</Layout>\n<script type=\"application/ld+json\">{\"@type\": \"WebSite\"}</script>\n",
            ),
            ("src/layouts/Layout.astro", "---\nconst { title } = Astro.props;\n---\n<html><body><slot /></body></html>\n"),
        ],
    );
    assert_eq!(node(&g, "src_routes_page_page")["label"], "Page");
    assert_eq!(node(&g, "src_pages_index_index")["language"], "typescript");
    let e = edges(&g);
    let used: BTreeSet<(&str, &str)> =
        e.iter().filter(|x| x.3 == "template").map(|x| (x.0.as_str(), x.1.as_str())).collect();
    assert_eq!(
        used,
        BTreeSet::from([
            ("src_routes_page_page", "src_lib_card_card"),
            ("src_pages_index_index", "src_layouts_layout_layout"),
        ])
    );
}
