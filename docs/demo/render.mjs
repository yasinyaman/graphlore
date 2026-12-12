// The videos of docs/demo, rendered: docs/demo/player.html drawn frame by frame
// in Chromium (Playwright) and put together by ffmpeg.
//
//   node docs/demo/render.mjs --graph /path/to/storefront/graphlore-out/graph.html
//   node docs/demo/render.mjs --session session-omp.json --graph ...
//
// writes, for the session script given (default session.json, the README's
// Claude Code session), docs/demo/graphlore-<client>.mp4 (1920×1200):
// graphlore-claude-code or graphlore-omp. `--graph` is the graph.html of the
// session's last build, or one written from that build's graph.json when the
// session asked for none (docs/demo/session.py says how the session is
// recorded); three of its views are screenshotted for the video's last scene.
// It also writes the .png, the frame a player shows before it plays (the first
// answer), the .gif the README shows (960×600 for Claude Code; 880×550 at half
// the frame rate for the longer omp session), made smaller by gifsicle when it
// is installed, and for the Claude Code video social.png (1200×630), the last
// card as the preview of a shared link.
// `--still SECONDS --out FILE.png` writes one frame, `--frames DIR` keeps them.
// Needs Playwright's Chromium (as benchmarks/viz_page.mjs does), ffmpeg, and
// the Inter and JetBrains Mono fonts installed.

import { execFileSync } from "child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync } from "fs";
import { createRequire } from "module";
import { tmpdir } from "os";
import { dirname, join, resolve } from "path";
import { fileURLToPath, pathToFileURL } from "url";

const require = createRequire(import.meta.url);
const { chromium } = require("playwright");

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const option = (name, fallback) => {
  const at = args.indexOf(`--${name}`);
  return at >= 0 ? args[at + 1] : fallback;
};
const graph = option("graph");
if (!graph) {
  console.error("usage: node docs/demo/render.mjs --graph PATH/graphlore-out/graph.html [--session session.json] [--fps 24] [--frames DIR] [--still SECONDS --out FILE.png]");
  process.exit(2);
}
const fps = Number(option("fps", "24"));
const still = option("still");
const session = JSON.parse(readFileSync(resolve(here, option("session", "session.json")), "utf8"));
const name = "graphlore-" + session.client.toLowerCase().replace(/[^a-z0-9]+/g, "-");

// The views of graph.html the last scene shows, by the session's client: the
// page's own address of each, and the title player.html gives it.
const VIEWS = {
  "Claude Code": [
    ["#f=map.communities", "Map: the communities"],
    ["#i=api_services_pricing_apply_discount&h=3", "Impact of apply_discount()"],
    ["#p=web_src_pages_checkout_checkoutpage_submit&to=api_repositories_orders_orderrepository_save",
     "Path: .submit() → .save()"],
  ],
  "omp": [
    ["#f=map.communities", "Map: the communities"],
    ["#i=api_services_checkout_cancel_order&h=3", "Impact of cancel_order()"],
    ["#p=web_src_pages_orderstatus_show&to=api_repositories_orders_orderrepository_set_status",
     "Path: show() → .set_status()"],
  ],
}[session.client];
const titles = VIEWS.map(view => view[1]);
const SCALE = 1.5;                       // 1280×800 CSS pixels, drawn at 1920×1200
// The window of player.html, inside its border and bar, is 1222×624; graph.html is
// drawn on a viewport a fifth larger and shown scaled down, so its drawings fit.
const ROOM = 1.2;
const INNER = { width: Math.round(1222 * ROOM), height: Math.round(624 * ROOM) };

const browser = await chromium.launch();
try {
  const shots = [];
  const viewer = await browser.newPage({ viewport: INNER, deviceScaleFactor: SCALE / ROOM, colorScheme: "dark" });
  for (const [view] of VIEWS) {
    await viewer.goto(pathToFileURL(resolve(graph)).href + view);
    await viewer.reload();               // a new address on the same page is not a new view's layout
    await viewer.waitForTimeout(3000);   // the layout settles
    shots.push("data:image/png;base64," + (await viewer.screenshot()).toString("base64"));
  }
  await viewer.close();

  const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: SCALE });
  const problems = [];
  page.on("console", message => { if (message.type() === "error") problems.push(message.text()); });
  page.on("pageerror", error => problems.push(String(error)));
  await page.addInitScript(([s, v, t]) => { window.SESSION = s; window.SHOTS = v; window.VIEWS = t; }, [session, shots, titles]);
  await page.goto(pathToFileURL(join(here, "player.html")).href);
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all([...document.images].map(img => img.decode()));
  });
  const duration = await page.evaluate(() => window.DURATION);

  if (still !== undefined) {
    await page.evaluate(t => window.seek(t), Number(still));
    await page.screenshot({ path: option("out", "frame.png") });
    console.log(`frame at ${still}s of ${duration.toFixed(1)}s`);
  } else {
    const kept = option("frames");      // a directory to keep the frames in, for another encoding
    const frames = kept ? resolve(kept) : mkdtempSync(join(tmpdir(), "graphlore-demo-"));
    mkdirSync(frames, { recursive: true });
    const count = Math.ceil(duration * fps);
    for (let frame = 0; frame < count; frame++) {
      await page.evaluate(t => window.seek(t), frame / fps);
      await page.screenshot({ path: join(frames, `f${String(frame).padStart(5, "0")}.png`) });
      if (frame % 200 === 0) console.log(`frame ${frame} / ${count}`);
    }
    const out = resolve(option("out", here));
    mkdirSync(out, { recursive: true });
    const input = ["-y", "-loglevel", "error", "-framerate", String(fps), "-i", join(frames, "f%05d.png")];
    execFileSync("ffmpeg", [...input, "-c:v", "libx264", "-preset", "slow", "-crf", "23",
      "-pix_fmt", "yuv420p", "-movflags", "+faststart", join(out, `${name}.mp4`)], { stdio: "inherit" });
    const readme = name === "graphlore-claude-code";      // the video the site and a shared link show
    // The README's animation: a GIF is all GitHub plays in a README. The omp
    // session is half as long again and scrolls more, so it is drawn smaller.
    const [rate, width, colors] = readme ? [12, 960, 160] : [6, 880, 64];
    const gif = `fps=${rate},scale=${width}:-1:flags=lanczos,split[a][b];` +
      `[a]palettegen=max_colors=${colors}:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle`;
    const animation = join(out, `${name}.gif`);
    execFileSync("ffmpeg", [...input, "-filter_complex", gif, animation], { stdio: "inherit" });
    try {      // about half the bytes, the text as sharp
      execFileSync("gifsicle", ["-O3", "--lossy=60", "--batch", animation], { stdio: "inherit" });
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      console.log("gifsicle is not installed: the .gif is as ffmpeg wrote it, about twice the size");
    }
    if (!kept) rmSync(frames, { recursive: true, force: true });

    const moments = await page.evaluate(() => window.MOMENTS);
    const small = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    await small.addInitScript(([s, v, t]) => { window.SESSION = s; window.SHOTS = v; window.VIEWS = t; }, [session, shots, titles]);
    await small.goto(pathToFileURL(join(here, "player.html")).href);
    await small.evaluate(async () => { await document.fonts.ready; });
    await small.evaluate(t => window.seek(t), moments.poster);
    await small.screenshot({ path: join(out, `${name}.png`) });
    if (readme) {
      // the card, cut to 1.9:1 around its middle and drawn 1200 wide
      await small.evaluate(t => window.seek(t), moments.card);
      const card = join(frames, "card.png");
      mkdirSync(frames, { recursive: true });
      await small.screenshot({ path: card, clip: { x: 0, y: 49, width: 1280, height: 672 } });
      execFileSync("ffmpeg", ["-y", "-loglevel", "error", "-i", card, "-vf", "scale=1200:630:flags=lanczos",
        join(out, "social.png")], { stdio: "inherit" });
      if (!kept) rmSync(frames, { recursive: true, force: true });
    }
    console.log(`${duration.toFixed(1)}s, ${count} frames: ${join(out, name)}.mp4 and .gif`);
  }
  if (problems.length) {
    console.error(problems.join("\n"));
    process.exitCode = 1;
  }
} finally {
  await browser.close();
}
