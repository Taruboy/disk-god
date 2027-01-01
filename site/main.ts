import { initPlayer } from "./player";

const videos = [...document.querySelectorAll("video")];

// <source media> picks the dark video by itself; a poster has no such thing.
if (matchMedia("(prefers-color-scheme: dark)").matches) for (const video of videos) video.poster = video.dataset.posterDark!;

initPlayer(videos, document.querySelector<HTMLButtonElement>("#toggle")!);

// A link in the phone menu goes to a part of this page, so the menu has to get out of the way.
const menu = document.querySelector<HTMLElement>("#menu")!;
menu.addEventListener("click", (event) => {
  if (event.target instanceof HTMLAnchorElement) menu.hidePopover();
});
