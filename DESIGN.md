# disk-god design system (cal.com style)

Adopted in v0.6.1 (2026-12-15), redrawn for v1.0.0 (2027-01-01). The app and its landing page share colours and type, not layout: the page is a page, the app is a Windows program.

- Every value lives in `ui/src/style.css`. Components use only those tokens.
- The colours come from the landing page's (`site/design/tokens.css`). Sizes, radii and density are the app's own. The visual language was read from cal.com. No Cal.com name, logo, copy or illustration is used.

## Colour: monochrome, colour only for status

| Token | Light | Dark | Role |
| --- | --- | --- | --- |
| `--canvas` | #ffffff | #161616 | the content area |
| `--bg` | #ffffff | #1c1c1c | lists, dialogs, inputs, secondary buttons |
| `--plate` | #f6f7f8 | #1f1f1f | sidebar, status bar, table head, boxes inside a list or a dialog |
| `--chip` | #ffffff | #2e2e2e | the chosen half of a toggle |
| `--surface` | #f3f4f6 | #2a2a2a | badges, the toggle, disabled fill |
| `--surface-hover` | #f3f4f6 | #262626 | hover |
| `--border` | #e5e7eb | white 10% | lines |
| `--border-strong` | #8b9099 | white 36% | input and checkbox edges, ≥3:1 |
| `--text` / `--text-muted` | #242424 / #61656f | #fafafa / #a1a1a1 | ink |
| `--accent` / `--on-accent` | #242424 / #fff | #e5e5e5 / #171717 | the primary action (no brand hue) |
| `--focus` | #6b7280 | #8f8f8f | 2px focus ring, offset 2px |
| `--reclaim` | #15803d | #4ade80 | reclaimable space |
| `--danger` | #c62828 | #f87171 | destructive action, "되돌릴 수 없음" |
| `--warn` | #b45309 | #fbbf24 | caution |

- Every text pair passes WCAG AA in both themes. The lowest pair measured on any screen is 4.56:1.
- Disabled sidebar labels use `--text-faint`. Disabled controls are exempt from the contrast rule.
- The treemap uses grey tiles for folders and files and a warm beige for system files, with a 2px gap between them.

## Layout: a program, not a page

- The window never scrolls. It is a frame with four fixed parts, and only the list area (`<main>`) scrolls.
- **No logo and no app name inside the window.** The Windows title bar already shows them.
- **Sidebar (200px):** drive field and scan button, the four tabs with line icons, 문제 알리기 and 도움말 at the bottom.
- **Title row (52px):** the tab's name and its one-line intro.
- **Status bar (26px):** what was scanned and when, 관리자 모드, and a rescan's progress with a thin bar.
- **Start screen:** the same frame, with a short prompt, the drive field and 스캔 시작 in the middle. The field and button are the same elements as in the sidebar: one grid in App.svelte places them in either spot.
- **Summary:** one strip with three cells: 사용 중 with a bar (ink = stays, green = reclaimable), 되찾을 수 있음, 원인 불명. A folder scan has two. When there is something to reclaim, the whole 되찾을 수 있음 cell is the jump to 정리 제안.
- **Below 880px:** the sidebar shrinks to its icons (names stay as tooltips and accessible names) and the drive field moves to the title row. **Below 620px:** row buttons go under the name, and the folder table drops the logical size and the bar. The window can't get smaller than 520x480.

## Behaviour

- The arrow cursor everywhere. Labels don't select; paths, details and dialog texts do.
- The web view's own right-click menu shows only on text fields and selected text. F5, Ctrl+R and Ctrl+P do nothing: a reload would throw the scan away.
- The scrolling keys reach the list from the sidebar too. Changing tab starts at the top of the list.

## Shape and depth

- **Radius:** 8px buttons and inputs, 6px rows, sidebar items and small buttons, 10px frames, 12px dialogs and the tour bubble.
- Frames are 1px lines. Only what floats (dialogs, tips, the tour bubble) has a shadow.

## Lists

- The groups of a tab share one frame with a line between them. Heads are 42px: a chevron, the name, a count badge, the total. The head of an open group sticks to the top of the list area while its rows scroll.
- Rows are 34px with a rounded hover tint and no lines. 정리 제안 rows have several lines of text each, so they keep a hairline between them. The folder table keeps its lines too.
- All sizes in a list end on one edge: head, rows and details.
- Details open in a `--plate` box under the row's name.
- The chevron is a CSS shape on `.caret`, turned by the button's `aria-expanded`. The CSP allows no data: URIs, so icons are inline SVG or CSS shapes.

## Controls

- **Buttons:** 32px high, 28px in rows, weight 500.
  - Secondary is white with a hairline.
  - Primary is near-black in light and near-white in dark.
  - Destructive is red.
  - Quiet (`.quiet`) is a borderless text button with a muted label, for per-row secondary actions that repeat on every row (추천하지 않기, 알림 끄기 and their undo).
- **Dialogs:** what is about to change sits in a `--plate` box. Buttons are right-aligned in Windows order: the action first, 취소 last. Focus starts on 취소.
- **Sidebar tabs:** the chosen one is a filled row. **List/treemap toggle:** the chosen half is a raised chip.
- **Links:** ink coloured. Paths and the jump links in 자세히 have a grey underline that darkens on hover, others underline on hover only. Jump links switch tab, scroll to the target, focus its head and ring its cards for 2 s (`lib/reveal.ts`).
- **"?" tips:** 18px tinted circles that fill with the primary colour when hovered or open.

## Type

- **Pretendard Variable** (OFL), bundled with the app, with Segoe UI and Malgun Gothic behind it. It adds about 2 MB to the installer.
- 14px body at line height 1.5, 13px secondary lines, 12px badges, table heads and the status bar, 16px tab name, 17px dialog titles, 20px summary figures, 28px scan percentage.
- Titles and figures are weight 600. Numbers are tabular.
