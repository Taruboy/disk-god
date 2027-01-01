import { beforeEach, describe, expect, it, vi } from "vitest";
import { initPlayer } from "./player";

type Entry = { target: Element; isIntersecting: boolean };
let notify: (entries: Entry[]) => void;
let options: IntersectionObserverInit | undefined;

beforeEach(() => {
  document.body.innerHTML = `<video id="v1"></video><video id="v2"></video><button hidden><svg><path/></svg><span></span></button>`;
  vi.stubGlobal("IntersectionObserver", class {
    constructor(cb: (entries: Entry[]) => void, o?: IntersectionObserverInit) { notify = cb; options = o; }
    observe() {}
  });
});

/** A video whose play() and pause() move `paused` the way a browser does. */
function video(id: string) {
  const v = document.getElementById(id) as HTMLVideoElement;
  let paused = true, time = 0;
  Object.defineProperty(v, "paused", { get: () => paused });
  Object.defineProperty(v, "currentTime", { get: () => time, set: (t: number) => { time = t; } });
  const play = vi.fn(async () => { paused = false; });
  v.play = play;
  v.pause = vi.fn(() => { paused = true; });
  /** The next play() rejects the way the browser names it. */
  const failNext = (name: string) => play.mockImplementationOnce(async () => { throw new DOMException("", name); });
  return { v, play, failNext };
}
const settle = () => new Promise((r) => setTimeout(r));
const show = async (el: Element, isIntersecting = true) => { notify([{ target: el, isIntersecting }]); await settle(); };

function setup() {
  const one = video("v1"), two = video("v2");
  const button = document.querySelector("button")!;
  const label = () => button.querySelector("span")!.textContent;
  const click = async () => { button.click(); await settle(); };
  initPlayer([one.v, two.v], button);
  return { one, two, button, label, click };
}

describe("initPlayer", () => {
  it("plays what is on screen", async () => {
    const { one, two, button, label } = setup();
    await show(one.v);
    await show(two.v, false);
    expect(options?.threshold).toBe(0.15);
    expect(one.play).toHaveBeenCalledTimes(1);
    expect(two.play).not.toHaveBeenCalled();
    expect(button.hidden).toBe(false);
    expect(label()).toBe("영상 멈춤");
  });

  it("the button stops all", async () => {
    const { one, two, label, click } = setup();
    await show(one.v);
    await show(two.v);
    expect([one.v.paused, two.v.paused]).toEqual([false, false]);
    await click();
    expect([one.v.paused, two.v.paused]).toEqual([true, true]);
    expect(label()).toBe("영상 재생");
  });

  it("resumes where it stopped", async () => {
    const { one, click } = setup();
    await show(one.v);
    one.v.currentTime = 3;
    await click();
    await click();
    expect(one.play).toHaveBeenCalledTimes(2);
    expect(one.v.currentTime).toBe(3);
  });

  it("stays paused while scrolling", async () => {
    const { one, two, click } = setup();
    await show(one.v);
    await click();
    await show(two.v);
    expect(two.play).not.toHaveBeenCalled();
  });

  it("rests off screen", async () => {
    const { one, label } = setup();
    await show(one.v);
    await show(one.v, false);
    expect(one.v.paused).toBe(true);
    expect(label()).toBe("영상 멈춤");
    await show(one.v);
    expect(one.v.paused).toBe(false);
  });

  it("autoplay blocked", async () => {
    const { one, label, click } = setup();
    one.failNext("NotAllowedError");
    await show(one.v);
    expect(label()).toBe("영상 재생");
    await click();
    expect(one.play).toHaveBeenCalledTimes(2);
    expect(one.v.paused).toBe(false);
    expect(label()).toBe("영상 멈춤");
  });

  it("one press is enough where every video needs a tap", async () => {
    const { one, two, button, label, click } = setup();
    // such a browser lets a video play only after its play() has once been called inside a click
    let inClick = false;
    button.addEventListener("click", () => { inClick = true; }, { capture: true });
    for (const { v, play } of [one, two]) {
      const plain = play.getMockImplementation()!;
      let allowed = false;
      play.mockImplementation(async () => {
        allowed ||= inClick;
        if (!allowed) throw new DOMException("", "NotAllowedError");
        return plain();
      });
      v.pause();
    }
    await show(one.v);
    expect(label()).toBe("영상 재생");
    await click();
    inClick = false;
    expect(two.v.paused).toBe(true);
    await show(two.v);
    expect(two.v.paused).toBe(false);
    expect(label()).toBe("영상 멈춤");
  });

  it("pressed while loading", async () => {
    const { one, label, click } = setup();
    // pause() before the video has loaded makes the earlier play() reject with AbortError, after the click
    let abort!: () => void;
    one.play.mockImplementationOnce(() => new Promise((_, reject) => { abort = () => reject(new DOMException("", "AbortError")); }));
    await show(one.v);
    await click();
    await click();
    abort();
    await settle();
    expect(label()).toBe("영상 멈춤");
    expect(one.v.paused).toBe(false);
  });

  it("one broken video", async () => {
    const { one, two, label } = setup();
    one.failNext("NotSupportedError");
    await show(one.v);
    await show(two.v);
    expect(label()).toBe("영상 멈춤");
    expect(two.v.paused).toBe(false);
  });
});
