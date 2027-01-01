// What each recording shows. `play` gets hold, until, move, click, scroll and home from record.mjs.
// Nothing here may ever press 삭제, even though the example data has no real files behind it.
const button = (page, name) => page.getByRole("button", { name });
const group = (page, name) => page.locator(`section[data-group=${name}]`);

const small = { viewport: { width: 760, height: 570 }, cursor: { x: 520, y: 500 }, width: 1200, gif: { width: 800, fps: 15 } };

async function tickTwo({ page, click, hold }) {
  await click(page.getByRole("checkbox", { name: "Windows 임시 파일 선택" }));
  await hold(0.5);
  await click(page.getByRole("checkbox", { name: "Adobe Photoshop 2025 캐시 선택" }));
}

export const scenes = {
  overview: {
    url: "?mock=empty&tour=0",
    viewport: { width: 1100, height: 720 },
    cursor: { x: 560, y: 420 },
    width: 1600,
    gif: { width: 960, fps: 15 },
    async play({ page, hold, until, click, move, home }) {
      const games = page.locator("section[data-kind=game] button.grp");
      await hold(0.6);
      await click(button(page, "스캔 시작"));
      await move({ x: 420, y: 400 });
      await until(games);
      await hold(0.9);
      await click(games, { x: 0.2 });
      await hold(2);
      await home();
      await hold(0.6);
    },
  },

  owners: {
    ...small,
    url: "?tab=owners&tour=0&scan=0",
    async play({ page, hold, until, click, move, scroll, home }) {
      const paths = page.locator(".detail button.path");
      await hold(0.6);
      await click(page.locator("section[data-kind=game] button.grp"), { x: 0.25 });
      await hold(0.7);
      await click(button(page, /^.{0,2}Elden Ring/), { x: 0.3 });
      await until(paths.first());
      await hold(0.4);
      await scroll(132, 0.7);
      await move(paths.nth(0), { x: 0.9, y: 0.6 });
      await hold(1.4);
      await move(paths.nth(1), { x: 0.66, y: 0.6 });
      await hold(1.8);
      await home();
      await hold(0.4);
    },
  },

  suggest: {
    ...small,
    url: "?tab=suggest&tour=0&scan=0",
    async play({ page, hold, click, move, home }) {
      const first = group(page, "removable");
      await hold(0.6);
      await click(first.locator("button.kind"), { x: 0.4 });
      await hold(0.5);
      await move(first.locator(".why").first(), { x: 0.3, y: 0.3 });
      await hold(1.1);
      await tickTwo({ page, click, hold });
      await hold(0.5);
      await move(first.locator("button.primary"), { x: 0.5, y: 1.25 });
      await hold(1.6);
      await home();
      await hold(0.4);
    },
  },

  confirm: {
    ...small,
    gif: undefined,
    url: "?tab=suggest&tour=0&scan=0",
    async setup({ page, hold, click, home }) {
      await click(group(page, "removable").locator("button.kind"), { x: 0.4 });
      await tickTwo({ page, click, hold });
      await home();
    },
    async play({ page, hold, until, click, home }) {
      const dialog = page.getByRole("dialog");
      await hold(0.7);
      await click(group(page, "removable").locator("button.primary"));
      await until(dialog);
      await hold(2.8);
      await click(dialog.getByRole("button", { name: "취소" }));
      await hold(0.5);
      await home();
      await hold(0.8);
    },
  },
};
