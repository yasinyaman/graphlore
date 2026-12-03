// graph.html in a real browser: does every section open, does the page keep to itself?
//
//   node benchmarks/viz_page.mjs REPO/graphlore-out/graph.html
//   node benchmarks/viz_page.mjs PAGE --graph REPO/graphlore-out/graph.json   # also: viewer.html given that graph.json
//   node benchmarks/viz_page.mjs PAGE --shots DIR                             # a screenshot of every tab (--2x: at twice the size)
//   node benchmarks/viz_page.mjs PAGE --perf                                  # layout and paint time at 400 / 2,000 / 10,000 nodes
//
// The unit tests run the page's marked blocks under node; this opens the whole
// page with Playwright's Chromium (`npm i playwright`, or a global one) and
// checks what only a browser shows: no console error and no CSP violation, no
// request beyond the file itself, every section and tab opening and selecting
// its first row, the node views, a path, the address restoring the view on a
// reload, pointer and keys, the palette, the phone sheet, the dark theme, and
// the viewer with no data given a graph.json. Run by hand after a change to
// `src/graphlore/viewer.html`; exits 1 when a check fails.
import { createRequire } from "module";
import { dirname, resolve } from "path";
import { fileURLToPath } from "url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const args = process.argv.slice(2);
const opt = name => { const k = args.indexOf(name); return k >= 0 ? args[k + 1] : null; };
const flag = name => args.includes(name);
const pagePath = args[0] && !args[0].startsWith("--") ? resolve(args[0]) : null;
if (!pagePath) { console.error("usage: node benchmarks/viz_page.mjs PAGE [--graph GRAPH.json] [--shots DIR] [--2x] [--perf]"); process.exit(2); }
const graphJson = opt("--graph") && resolve(opt("--graph"));
const shots = opt("--shots") && resolve(opt("--shots"));
const viewer = resolve(dirname(fileURLToPath(import.meta.url)), "../src/graphlore/viewer.html");
const url = "file://" + pagePath;

const failures = [];
const check = (what, ok, detail) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail ? "  " + detail : ""}`);
  if (!ok) failures.push(what);
};
const browser = await chromium.launch();
const errors = [], requests = [];
const open = async (o, address) => {
  const ctx = await browser.newContext(Object.assign({ viewport: { width: 1440, height: 900 }, deviceScaleFactor: flag("--2x") ? 2 : 1 }, o));
  const page = await ctx.newPage();
  page.on("console", m => { if (m.type() === "error" || m.type() === "warning") errors.push(`${m.type()}: ${m.text()}`); });
  page.on("pageerror", e => errors.push("pageerror: " + String(e.stack || e).split("\n").slice(0, 4).join(" | ")));
  page.on("request", r => { if (!r.url().startsWith("file://")) requests.push(r.url()); });
  await page.goto(address);
  await page.waitForFunction(() => typeof screen === "object" && screen && "rows" in screen, null, { timeout: 60000 }).catch(() => {});
  return page;
};
const settle = (page, ms) => page.waitForTimeout(ms || 250);
const shot = async (page, name) => { if (shots) await page.screenshot({ path: `${shots}/${name}.png` }); };

// --- every section and tab ---------------------------------------------------
let t0 = Date.now();
let page = await open({}, url);
console.log(`loaded in ${Date.now() - t0} ms: ${await page.title()}`);
const tabs = await page.evaluate(() => SECTIONS.flatMap(s => s.tabs.map(t => s.id + "." + t.id)));
check("the page has its sections", tabs.length >= 20, `${tabs.length} tabs`);
let n = 0;
for (const id of tabs) {
  await page.evaluate(id => go(sec(id)), id);
  await settle(page);
  const info = await page.evaluate(() => ({ rows: screen.rows.length, items: view ? view.items.length : 0, title: screen.title,
    empty: screen.empty || "", hash: location.hash }));
  let selected = true, detail = `${info.rows} rows, ${info.items} drawn`;
  if (info.rows) {
    await page.evaluate(() => tableSelect(table.order[0], true));
    await settle(page);
    const s = await page.evaluate(() => ({ k: route.k, insp: document.getElementById("insp").textContent.length }));
    selected = s.k !== undefined && s.insp > 0;
  } else detail += info.empty ? ` (${info.empty.slice(0, 70)})` : "";
  check(id, !!info.title && info.hash.startsWith("#f=") && selected && (info.rows > 0 || !!info.empty), detail);
  await shot(page, `${String(n++).padStart(2, "0")}-${id}`);
}

// --- a node's views, a path, the address --------------------------------------
const busiest = await page.evaluate(() => { let b = 0; for (let i = 0; i < N; i++) if (!nExt(i) && nKind(i) !== "file" && nDeg(i) > nDeg(b)) b = i; return nId(b); });
for (const [v, name] of [["n", "neighbourhood"], ["i", "impact"], ["t", "tests"]]) {
  await page.evaluate(([v, id]) => go({ v, n: id }), [v, busiest]);
  await settle(page, 300);
  const r = await page.evaluate(() => ({ rows: screen.rows.length, items: view ? view.items.length : 0, hash: location.hash }));
  check(`${name} of ${busiest}`, r.hash.startsWith(`#${v}=`) && r.items > 0, `${r.rows} rows, ${r.items} drawn`);
  await shot(page, `node-${name}`);
}
await page.evaluate(id => go({ v: "n", n: id }), busiest);
await settle(page, 300);
const other = await page.evaluate(() => { const r = screen.rows.find(x => x.node >= 0 && x.node !== idIndex.get(route.n)); return r ? nId(r.node) : null; });
if (other) {
  await page.evaluate(([a, b]) => go({ v: "p", a, b }), [other, busiest]);
  await settle(page, 300);
  const r = await page.evaluate(() => ({ steps: screen.rows.length, hash: location.hash }));
  check("a path between two nodes", r.steps > 0 && r.hash.startsWith("#p=") && r.hash.includes("&to="), `${r.steps} steps`);
  await shot(page, "path");
}
const before = await page.evaluate(() => ({ href: location.href, title: screen.title }));
await page.goto("about:blank"); await page.goto(before.href);
await page.waitForFunction(() => typeof screen === "object" && screen && "rows" in screen);
check("the address restores the view on a reload", (await page.evaluate(() => screen.title)) === before.title, before.title);

// --- pointer and keys ----------------------------------------------------------
await page.evaluate(() => go(sec("map.communities")));
await settle(page, 2500);
const at = async k => page.evaluate(k => { const it = view.items[k], [x, y] = toScreen(it.x, it.y), r = cv.getBoundingClientRect(); return [x + r.left, y + r.top]; }, k);
let [x, y] = await at(0);
await page.mouse.move(x, y); await settle(page, 120);
check("hovering names what is under the pointer", await page.evaluate(() => tip.style.display !== "none" && tip.textContent.length > 0));
await page.mouse.click(x, y); await settle(page, 300);
check("a click selects the row", await page.evaluate(() => route.k !== undefined && table.selected === route.k && location.hash.includes("&k=")));
const scale = await page.evaluate(() => cam.scale);
await page.mouse.wheel(0, -400); await settle(page, 250);
check("the wheel zooms", (await page.evaluate(() => cam.scale)) > scale);
await page.mouse.dblclick(x, y); await settle(page, 600);
check("a double click opens", await page.evaluate(() => location.hash.startsWith("#c=")), await page.evaluate(() => location.hash));
await page.focus("#grid");
await page.keyboard.press("ArrowDown"); await page.keyboard.press("ArrowDown"); await settle(page);
check("the arrow keys move through the rows", await page.evaluate(() => route.k !== undefined && picked >= 0));
await page.keyboard.press("Enter"); await settle(page, 500);
check("Enter opens the row", await page.evaluate(() => location.hash.startsWith("#n=")), await page.evaluate(() => location.hash));
const sought = await page.evaluate(() => { const k = (view.items.find(it => it.node !== undefined && it.node !== idIndex.get(route.n) && /^\w{4,}/.test(nLabel(it.node))) || {}).node; return k === undefined ? null : [nId(k), nLabel(k).match(/^\w+/)[0]]; });
if (sought) {
  await page.keyboard.press("/"); await page.keyboard.type(sought[1]); await settle(page, 300);
  await shot(page, "palette");
  const offered = await page.evaluate(() => document.querySelectorAll("#hits > *").length);
  await page.keyboard.press("Enter"); await settle(page, 500);
  check("the palette finds a node", offered > 0 && await page.evaluate(() => document.getElementById("palette").hidden && /^#[ncf]=/.test(location.hash)),
    `"${sought[1]}": ${offered} offered, ${await page.evaluate(() => location.hash)}`);
}
await page.keyboard.press("Escape"); await settle(page, 200);
await page.evaluate(() => go(sec("map.communities"))); await settle(page, 300);
await page.click("#view-pop summary"); await page.uncheck("#f-tests"); await settle(page, 400);
check("a filter is in the address", await page.evaluate(() => location.hash.includes("&o=") && !show.tests));
await page.goBack(); await settle(page, 400);
check("Back restores the filters", await page.evaluate(() => show.tests && !location.hash.includes("&o=")));
await page.context().close();

// --- phone ---------------------------------------------------------------------
page = await open({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, hasTouch: true, isMobile: true }, url);
await settle(page, 1200);
await shot(page, "phone-1");
await page.tap("#sheet-list"); await settle(page, 400);
check("the phone's sheet lists the rows", await page.evaluate(() => document.querySelectorAll("#grid .r").length > 0));
await shot(page, "phone-2-list");
await page.evaluate(() => tableSelect(table.order[0], true)); await settle(page, 400);
check("the phone's sheet shows the details", await page.evaluate(() => document.getElementById("insp").textContent.length > 0));
await shot(page, "phone-3-details");
await page.context().close();

// --- dark ----------------------------------------------------------------------
page = await open({ colorScheme: "dark" }, url + "#f=rankings.pagerank");
await settle(page, 1500);
const bg = await page.evaluate(() => getComputedStyle(document.body).backgroundColor.match(/\d+/g).slice(0, 3).map(Number));
check("the dark theme follows the system", bg.reduce((a, b) => a + b, 0) < 200, `background rgb(${bg.join(", ")})`);
await shot(page, "dark");
await page.context().close();

// --- the viewer with no data, given a graph.json ---------------------------------
if (graphJson) {
  page = await open({}, "file://" + viewer);
  check("viewer.html alone asks for a graph.json", await page.evaluate(() => !document.getElementById("welcome").hidden));
  await page.setInputFiles("#file", graphJson);
  await page.waitForFunction(() => typeof N === "number" && N > 0, null, { timeout: 60000 }).catch(() => {});
  await settle(page, 800);
  check("viewer.html reads a graph.json", await page.evaluate(() => N > 0 && screen.rows.length > 0), await page.evaluate(() => `${N} nodes`));
  for (const [id, wants] of [["rankings.degree", true], ["state.nodes", null], ["health.graph", true], ["findings.surprises", false]]) {
    await page.evaluate(id => go(sec(id)), id); await settle(page);
    const r = await page.evaluate(() => ({ rows: screen.rows.length, empty: screen.empty || "" }));
    check(`  ${id} without a build's analysis`, wants === null || (wants ? r.rows > 0 : r.rows === 0 && r.empty.length > 0),
      r.rows ? `${r.rows} rows` : r.empty.slice(0, 70));
  }
  await shot(page, "viewer-loaded");
  await page.context().close();
}

// --- time ------------------------------------------------------------------------
if (flag("--perf")) {
  t0 = Date.now();
  page = await open({}, url + "#f=map.nodes");
  console.log(`ready in ${Date.now() - t0} ms`);
  console.log(await page.evaluate(() => { const t = performance.now(); JSON.parse(document.getElementById("graph-data").textContent); return `parsing the data ${Math.round(performance.now() - t)} ms`; }));
  for (const cap of [400, 2000, 10000]) {
    console.log(await page.evaluate(cap => {
      const t = performance.now();
      opts.cap = cap; refresh();
      const built = performance.now() - t, med = a => a.sort((x, y) => x - y)[Math.floor(a.length / 2)];
      const ticks = [], paints = [];
      for (let k = 0; k < 15; k++) {
        let s = performance.now(); tick(view); ticks.push(performance.now() - s);
        Object.assign(cam, fitBox(view));
        s = performance.now(); paint(); paints.push(performance.now() - s);
      }
      return `at most ${cap}: ${view.items.length} nodes, ${view.links.length} links | view ${built.toFixed(0)} ms | layout step ${med(ticks).toFixed(1)} ms | paint ${med(paints).toFixed(1)} ms`;
    }, cap));
  }
  console.log(await page.evaluate(() => {
    let t = performance.now(); table.sort = { col: "name", dir: "a" }; tableOrder(); tableRender(true);
    const sorted = performance.now() - t;
    t = performance.now(); const hits = search("a").length;
    return `sorting ${table.rows.length} rows ${sorted.toFixed(0)} ms | a search ${(performance.now() - t).toFixed(0)} ms (${hits} hits)`;
  }));
  await page.context().close();
}

const seen = [...new Set(errors)];
check("no console error, warning or CSP violation", !seen.length, seen.slice(0, 8).join(" ; "));
check("no request beyond the file", !requests.length, requests.slice(0, 5).join(" "));
await browser.close();
console.log(failures.length ? `\n${failures.length} failed: ${failures.join("; ")}` : "\nall passed");
process.exit(failures.length ? 1 : 0);
