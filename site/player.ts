const PLAY = "M7 4v16l13-8z";
const PAUSE = "M6 4h4v16H6zM14 4h4v16h-4z";

/** Plays the videos that are on screen, and lets one button stop and resume all of them. */
export function initPlayer(videos: HTMLVideoElement[], button: HTMLButtonElement): void {
  let paused = false;
  const onScreen = new Set<Element>();

  function setPaused(value: boolean) {
    paused = value;
    button.querySelector("span")!.textContent = paused ? "영상 재생" : "영상 멈춤";
    button.querySelector("path")!.setAttribute("d", paused ? PLAY : PAUSE);
    videos.forEach(update);
  }

  function update(video: HTMLVideoElement) {
    if (paused || !onScreen.has(video)) return video.pause();
    if (video.paused) play(video);
  }

  function play(video: HTMLVideoElement) {
    video.play().catch((error: DOMException) => {
      // Only blocked autoplay stops everything. AbortError is our own pause(); a broken video keeps its poster.
      if (error.name === "NotAllowedError") setPaused(true);
    });
  }

  button.addEventListener("click", () => {
    // Some browsers let a video play only after a play() made inside a click, so start them all here;
    // setPaused then rests the ones off screen.
    if (paused) videos.forEach(play);
    setPaused(!paused);
  });
  const observer = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) onScreen.add(target);
        else onScreen.delete(target);
        update(target as HTMLVideoElement);
      }
    },
    { threshold: 0.15 },
  );
  setPaused(false);
  button.hidden = false;
  for (const video of videos) observer.observe(video);
}
