// Landing for the summary's jump links (자세히 → 주인별, 되찾을 수 있음 → 정리 제안): scroll the target in, focus it,
// ring its cards for 2 s (.flash in style.css). Reduced motion: instant scroll, and the ring holds instead of fading.
const timers = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>();

export function reveal(head: HTMLElement, cards: HTMLElement[]) {
  const still = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches;
  head.scrollIntoView?.({ block: "start", behavior: still ? "auto" : "smooth" });
  head.focus({ preventScroll: true });
  for (const c of cards) {
    clearTimeout(timers.get(c));
    c.classList.remove("flash");
    void c.offsetWidth; // restart the animation on a second click
    c.classList.add("flash");
    timers.set(c, setTimeout(() => c.classList.remove("flash"), 2000));
  }
}
