// Records the landing page's videos and the README's GIFs from the app's own UI with its example data.
// Needs Microsoft Edge and ffmpeg. From site/ after `npm ci` here and in ui/: npm run record [-- overview owners ...]
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";
import { createServer } from "vite";
import { scenes } from "./scenes.mjs";

const FPS = 30;
const LOOP_FADE = 0.4; // seconds over which the last frame turns into the first one
// without these tags a browser may guess the colours wrong, and the video would not match its poster
const BT709 = ["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"];
const START = new Date("2027-01-04T10:00:00+09:00");
const repo = fileURLToPath(new URL("../../", import.meta.url));
const media = join(repo, "site/public/media"), images = join(repo, "docs/images");

const running = new Set();
function ffmpeg(args) {
  const child = spawn("ffmpeg", ["-v", "error", "-y", ...args], { stdio: ["pipe", "ignore", "inherit"] });
  running.add(child);
  const done = once(child, "close").then(([code]) => { running.delete(child); if (code) throw new Error(`ffmpeg failed: ${args.join(" ")}`); });
  return { stdin: child.stdin, done };
}

// Runs in the page: the mouse pointer that screenshots leave out.
function addCursor() {
  const cursor = document.createElement("div");
  cursor.id = "rec-cursor";
  cursor.style.cssText = "position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none;transform-origin:3px 2px;filter:drop-shadow(0 1px 2px #0006)";
  cursor.innerHTML = '<svg width="26" height="30" viewBox="0 0 26 30" style="display:block"><path d="M3 2v21l5.2-4.8 3.6 8.3 3.9-1.7-3.6-8.1h7.3z" fill="#111" stroke="#fff" stroke-width="1.8" stroke-linejoin="round"/></svg>';
  document.body.append(cursor);
}

// Runs in the page: CSS transitions and animations move by the recording's clock, not by the PC's.
function stepAnimations(ms) {
  for (const a of document.getAnimations()) {
    if (a.playState !== "paused") { a.pause(); a.currentTime = 0; }
    a.currentTime += ms;
    const { endTime } = a.effect.getComputedTiming();
    if (a.currentTime >= endTime) a.finish();
  }
}

async function open(browser, scene, theme) {
  const context = await browser.newContext({ viewport: scene.viewport, deviceScaleFactor: 2, colorScheme: theme, locale: "ko-KR", timezoneId: "Asia/Seoul" });
  const page = await context.newPage();
  page.on("pageerror", (e) => { throw e; });
  await page.clock.install({ time: START });
  await page.goto(`http://localhost:5173/${scene.url}`);
  await page.clock.pauseAt(new Date(START.getTime() + 60_000));
  await page.getByRole("heading", { level: 1 }).waitFor();
  await page.evaluate(() => document.fonts.ready);
  await page.evaluate(addCursor);
  return { context, page, cdp: await context.newCDPSession(page) };
}

async function record(browser, name, theme, temp) {
  const scene = scenes[name];
  const { context, page, cdp } = await open(browser, scene, theme);
  const raw = join(temp, `${name}-${theme}.mkv`), first = join(temp, `${name}-${theme}.png`);
  const encoder = ffmpeg(["-f", "image2pipe", "-c:v", "png", "-framerate", `${FPS}`, "-i", "-", "-c:v", "libx264rgb", "-qp", "0", "-preset", "ultrafast", raw]);
  let frames = 0, clock = 0, recording = false;
  let at = { ...scene.cursor };

  async function frame() {
    clock += 1;
    const ms = Math.round((clock * 1000) / FPS) - Math.round(((clock - 1) * 1000) / FPS);
    await page.clock.runFor(ms);
    await page.evaluate(stepAnimations, ms);
    if (!recording) return;
    const shot = Buffer.from((await cdp.send("Page.captureScreenshot", { format: "png", optimizeForSpeed: true })).data, "base64");
    if (!frames) writeFileSync(first, shot);
    frames += 1;
    if (!encoder.stdin.write(shot)) await once(encoder.stdin, "drain");
  }
  const draw = (press = 1) => page.evaluate(([x, y, s]) => {
    document.getElementById("rec-cursor").style.transform = `translate(${x - 3}px, ${y - 2}px) scale(${s})`;
  }, [at.x, at.y, press]);
  /** Runs `step(0..1)` once per frame, eased. */
  async function tween(seconds, step) {
    const count = Math.max(1, Math.round(seconds * FPS));
    for (let i = 1; i <= count; i++) {
      await step((1 - Math.cos((Math.PI * i) / count)) / 2);
      await frame();
    }
  }
  const api = {
    page,
    hold: (seconds) => tween(seconds, () => {}),
    /** Records on until the element is there. */
    async until(target) {
      for (let left = 10 * FPS; !(await target.isVisible()); left--) {
        if (!left) throw new Error(`${name}: ${target} did not appear`);
        await frame();
      }
    },
    /** Moves the cursor to a point, or to a spot inside an element (fractions of its box). */
    async move(target, { x = 0.5, y = 0.5, seconds } = {}) {
      let to = target;
      if (typeof target.boundingBox === "function") {
        const box = await target.boundingBox();
        to = { x: box.x + box.width * x, y: box.y + box.height * y };
      }
      const from = at;
      await tween(seconds ?? 0.35 + Math.hypot(to.x - from.x, to.y - from.y) / 900, async (t) => {
        at = { x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t };
        await page.mouse.move(at.x, at.y);
        await draw();
      });
    },
    async click(target, options) {
      if (target) await api.move(target, options);
      await tween(0.1, (t) => draw(1 - 0.14 * t));
      await page.mouse.down();
      await page.mouse.up();
      await tween(0.14, (t) => draw(0.86 + 0.14 * t));
    },
    /** Scrolls the app's list (the window itself never scrolls). */
    async scroll(pixels, seconds = 0.7) {
      const list = page.locator("main");
      const from = await list.evaluate((el) => el.scrollTop);
      await tween(seconds, (t) => list.evaluate((el, y) => { el.scrollTop = y; }, from + pixels * t));
    },
    /** Back to where the cursor started, so the loop has no jump. */
    home: () => api.move(scene.cursor),
  };

  await page.mouse.move(at.x, at.y);
  await draw();
  await api.hold(0.3);
  await scene.setup?.(api);
  recording = true;
  await api.hold(0.1);
  await scene.play(api);
  encoder.stdin.end();
  await encoder.done;
  await context.close();

  const seconds = frames / FPS;
  const loop = (after) => ["-i", raw, "-loop", "1", "-framerate", `${FPS}`, "-t", `${LOOP_FADE + 0.1}`, "-i", first, "-filter_complex",
    `[0]fps=${FPS}[a0];[1]fps=${FPS}[b0];[a0][b0]xfade=duration=${LOOP_FADE}:offset=${(seconds - LOOP_FADE).toFixed(3)},${after}`];
  const out = [join(media, `${name}-${theme}.mp4`), join(media, `${name}-${theme}.webp`)];
  const jobs = [
    ffmpeg([...loop(`scale=${scene.width}:-2:flags=lanczos+accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv,format=yuv420p`), ...BT709, "-c:v", "libx264", "-preset", "slow", "-crf", "22", "-movflags", "+faststart", "-an", out[0]]),
    ffmpeg(["-i", first, "-vf", `scale=${scene.width}:-2:flags=lanczos`, "-c:v", "libwebp", "-quality", "86", out[1]]),
  ];
  if (scene.gif && theme === "light") {
    out.push(join(images, `${name}.gif`));
    jobs.push(ffmpeg([...loop(`fps=${scene.gif.fps},scale=${scene.gif.width}:-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle`), out[2]]));
  }
  await Promise.all(jobs.map((j) => j.done));
  for (const file of out) console.log(`${file.slice(repo.length).replaceAll("\\", "/")}  ${(statSync(file).size / 1024).toFixed(0)} KB  ${seconds.toFixed(1)} s`);
}

const names = process.argv.slice(2).length ? process.argv.slice(2) : Object.keys(scenes);
mkdirSync(media, { recursive: true });
mkdirSync(images, { recursive: true });
const temp = mkdtempSync(join(tmpdir(), "disk-god-record-"));
const server = await createServer({ root: join(repo, "ui"), configFile: join(repo, "ui/vite.config.ts"), logLevel: "error" });
const browser = await chromium.launch({ channel: "msedge" });
try {
  await server.listen();
  const queue = names.flatMap((name) => ["light", "dark"].map((theme) => [name, theme]));
  const worker = async () => { for (let job; (job = queue.shift()); ) await record(browser, ...job, temp); };
  await Promise.all([worker(), worker(), worker(), worker()]);
} catch (error) {
  console.error(error); // before the cleanup below can fail too
  process.exitCode = 1;
} finally {
  await Promise.all([...running].map((child) => { child.kill(); return once(child, "close"); }));
  await browser.close();
  await server.close();
  rmSync(temp, { recursive: true, force: true });
}
