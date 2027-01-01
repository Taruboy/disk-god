// Makes public/og.png, the picture shown when the page is shared. Run after record.mjs: node record/og.mjs
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { chromium } from "playwright-core";

const file = (path) => fileURLToPath(new URL(path, import.meta.url));
const dataUrl = (type, bytes) => `data:${type};base64,${bytes.toString("base64")}`;
const frame = execFileSync("ffmpeg", ["-v", "error", "-ss", "9", "-i", file("../public/media/overview-light.mp4"), "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"], { maxBuffer: 1 << 26 });

const browser = await chromium.launch({ channel: "msedge" });
const page = await browser.newPage({ viewport: { width: 1200, height: 630 } });
await page.setContent(`<style>
  @font-face { font-family: Pretendard; font-weight: 45 920; src: url(${dataUrl("font/woff2", readFileSync(file("../node_modules/pretendard/dist/web/variable/woff2/PretendardVariable.woff2")))}); }
  body { margin: 0; height: 630px; overflow: hidden; background: #f3f4f6; color: #242424; font: 700 58px/1.25 Pretendard; letter-spacing: -0.02em; }
  header { padding: 52px 64px 0; }
  div { display: flex; align-items: center; gap: 16px; margin-bottom: 18px; font-size: 32px; }
  .shot { display: block; width: 1072px; margin: 34px 64px 0; border-radius: 18px; box-shadow: 0 0 0 1px #0f234b1f, 0 24px 64px -8px #0f1e3252; }
</style>
<header><div><img width="52" height="52" src="${dataUrl("image/png", readFileSync(file("../public/icon.png")))}">disk-god</div>내 컴퓨터 용량, 누가 쓰고 있을까요?</header>
<img class="shot" src="${dataUrl("image/png", frame)}">`);
await page.evaluate(() => document.fonts.ready);
await page.screenshot({ path: file("../public/og.png") });
await browser.close();
