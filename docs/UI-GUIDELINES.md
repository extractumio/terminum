# terminum UI guidelines

Binding on humans and AI for any change to the Page (`web/static/`) or the Panel (`ui/src/`).
Behavior lives in the specs; this file says what the UI looks like, what to reuse, and what to
check before a UI change is done. Where the code disagrees, it moves to this file when that area
is next changed. CLAUDE.md and the specs win over this file; CLAUDE.md §1's fail-loud rule holds
here: an error shows in place, never only in the console.

## 1. Principles

| Principle | Rule |
| --- | --- |
| Terminal first | The terminal gets the space; chrome is one header row, one list, floating buttons only where the thumb is. Nothing covers terminal text without a way to dismiss it. |
| IDE-standard | Controls look and behave like VS Code / iTerm2 / macOS: segmented controls, ghost icon buttons, popover menus, modal dialogs for irreversible actions. No novel widgets. |
| Phone = finger-sized | Under `(max-width: 860px)` or `(pointer: coarse)` every tappable target is ≥ 44 × 44 px (≥ 40 inside a list row whose height is 40); text fields keep their role's size (§4.6). |
| Theme-driven colors | Surfaces, text, lines and accent derive from the session's theme (`--t-bg`, `--t-fg`, `--accent`). Fixed hues only for meaning that must not change with the theme (§2.2), and they must read on a light theme too. |
| One look per kind | Two controls of the same kind share one class and one rule. Style by class; ids are for behavior and tests. |
| Surfaces, not lines | Elements are set apart by space or by a step of background (§2.1); a 1px line only for a tree guide or rendered content. |
| No edge stripes | Never a colored line along a box's side (a `border-left`, a colored inset `box-shadow`): the material's edges are light and shade only (§2.7). A box set apart by what it holds (a comment, an agent's questions, the plan's Now, a data error) carries a straight bar inside it at its left, as a session row's folder bar (`.pbar`): 4px wide, rounded, 7px in from the box's edges, in `--lbar` (controls.css, a box's left bar). A group is tinted; a mark beside a row is the list's wavy line (`--wave-line`); a line that names its project (a waiting session's or task's reminder) carries the project's dot (8px, round, as `.pdot`) before its mark. |
| A worn instrument panel | After todobem: matte surfaces with almost square corners, edges as a light catch on top and a shade below, recessed fields, keys that are matte and slightly raised, a fine grain on the chrome; never on terminal text. Round things stay blobs, never circles (§2.7). |
| Calm motion | Feedback ≤ 120 ms, a window pops in ≤ 280 ms and goes in 180 ms; a key only changes color and sinks into the panel when pressed (no ripple, no swing); blobs keep their drift and pulse; nothing moves in the terminal; one `prefers-reduced-motion: reduce` off-switch (§2.8). |

## 2. Tokens

The design code is `web/static/tokens.css` (loaded first; the Panel imports it): every step,
surface, size, shape and timing by name. A rule uses a token, never a new value; a new value is
added there first, with its role, and here.

### 2.1 Theme colors and surfaces (`tokens.css`; the theme by app.js on `:root`)

Each surface is `--t-fg` mixed into `--t-bg` (§1, Surfaces, not lines).

| Token | Use |
| --- | --- |
| `--t-bg`, `--t-fg` | Terminal background and text; the base of every mix (style.css defaults, app.js per session). |
| `--surface-0` | `--t-bg`: the terminal, Files, View. |
| `--surface-1` = `--chrome` | Sidebar, header, menu, dialogs (`fg 6%`). |
| `--surface-2` | Raised on the chrome: secondary buttons, the segment track, row hover (`fg 9%`). |
| `--surface-3` = `--chrome-2` | Floating: popovers, footer forms, fields on the chrome, hover on the chrome (`fg 12%`). |
| `--surface-4` | Hover and pressed on a floating surface; Cancel in a form (`fg 18%`). |
| `--line` | The few lines left: tree guides (`.kids`, the Panel's guides), rendered content (`fg 16%`). Never round a field (§2.7). |
| `--muted`, `--faint` | Secondary text, idle icons, placeholders (`fg 58%`); a quiet dot (`fg 40%`). |
| `--muted-text` | Small secondary text that must reach 4.5:1 (the plan's percent, progress and pane text): `--muted`, on a light theme `fg 75%` (`--muted` is 3.2–3.6:1 there). |
| `--shadow-near`, `--shadow-far` | A floating button's shadow; a box's: its edges (`--m-edge`, §2.7) and a deep drop, `#000` at `--shadow-a` (40%, 18% on a light theme). |
| `--accent` | The theme's cursor color while it reads on `--t-bg` (4.5:1); else the same hue lighter on a dark background, darker on a light one, until it does, and for a grey cursor (no hue to keep: an inverted one, white on white) the theme's text color (contrast.js `accentColor`): selection, primary button fill under `--t-bg` text (so 4.5:1 too), active tab. |
| `--ring` | The focus ring: `--accent`. |
| `--link` | A link (Markdown, `.linklike`): the theme's link color (its `link`, else its ANSI 12) while it reads on `--t-bg` (4.5:1); else the same hue lighter on a dark background, darker on a light one, until it does (contrast.js `readable`, the Panel's too); `#6ea8fe`, `#2f6fdf` on a light theme, without one. |
| `--sel`, `--selfg` | Terminal text selection. |
| `--size` | Terminal font size; also what §4.6 names (tmux.css). |
| `:root.light` | Set by app.js when the theme says `dark: false`: lighter shadows, darker folder hues. |
| `--ui`, `--term-font` | Chrome font; terminal font (also forms and dialogs, §4.6). |

The Panel has its own names (`ui/src/style.css`: `--bg`, `--bg-2`, `--bg-hover`, `--fg-dim`,
`--fg-faint`, `--line`, `--accent`, `--ok`, `--warn`, `--bad`); under `html.themed` they map onto
the same theme. Map: `--chrome`≈`--bg-2`, `--chrome-2`≈`--bg-hover`, `--muted`≈`--fg-dim`.

Hover fill inside a `--chrome-2` popover: `--surface-4`.
Selected list row: `color-mix(in srgb, var(--accent) 16%, var(--chrome))`. Pressed segment:
`color-mix(in srgb, var(--accent) 22%, var(--chrome-2))`.

### 2.2 Fixed hues (by meaning)

| Meaning | Token / value | Where |
| --- | --- | --- |
| Bookmark | `--mark: #ff9f1a` (marks.css) | Everything about bookmarks, its dialog's primary. |
| Bookmark and reminder marks | `.wave.mark`, `.wave.remind` (marks.css) | Wavy lines beside a row's folder bar, never a straight strip; side by side when a project has both. |
| Ask, a quote asked about | `--ask: color-mix(in srgb, cornflowerblue 55%, #fff)`, text on it `--ask-ink: #0f1a33` (marks.css) | The Ask button, its dialog's primary, a quote's wave beside its text and on the right edge: never a bar there. |
| An answer's end | `--answer`: cornflowerblue 45% into white, plain on a light theme (marks.css) | Its bar on the right edge. |
| Reminder | `--remind: #e8a3dc`, text on it `--remind-ink: #2a0f25`, its text on the theme `--remind-text` (mixed into `--t-fg`) (reminders.css) | The bell, its count, its pane's primary and "up now", a row's strip, the dialog's primary for a reminder. |
| This Mac / a host | `--local: #4f9dff`; a host: `oklch(var(--host-l) var(--host-c) <hue>)`, its hue one of `HOST_HUES` (dircolors.js) by its name, set as `--hostc`; `--host-label: cornflowerblue` where no host is known | A row's host, a host's group label, marks and `.tsess` pill. |
| Who wrote a task's comment, who sent a message | `--said-human: cornflowerblue`, `--said-agent: #6fa8a1`, `--said-system: #8e96b5`; an agent's questions `--waiting` | The bar inside a comment's left edge and its author's name (mixed into `--t-fg`) in a task's window; an agent's and Dispatcher's stay muted and near each other. The sender's word in a row of the Message history (You, Manager, Dispatcher), never its bar: that is its project's. |
| Danger / error | `--danger: #ff6b5e` (a dot or icon), `--danger-text` (= danger 80% into `--t-fg`, 45% on a light theme for 4.5:1: every error text), `--danger-fill: #b3372e` (fills), `--danger-ink: #ffffff` (text on those fills) | Remove/Close/Sign out, error lines, a failed host's state, `#status`, confirm primary, armed delete. |
| Done / ok | `--ok: #5cc285` (a bar or dot); `--ok-fill: #2f7d4f` (fills) | `#restored`, update chip; an agent's subscription bars under 40% (40–90% `--waiting`, over 90% `--danger`). |
| Warning / waiting | `--warn-fill: #9a6a12`; `--waiting: #ffb020` (a dot, a bar or edge, never text) | `#stall`, `#sized`, waiting cards. |
| A type's tag on the theme | its hue (`--ok`, `--waiting`, `--danger`, `--muted`) at `--label-share` (40%) over `--t-bg` as its fill; its word in `--label-ink`: the theme's text color made to read on every such fill (contrast.js `labelInk`, 4.5:1 on a dark or a light background) | A report's type (`.rkind`, inbox.css). |
| The Dashboard's kinds and verdicts | `--act-*` (the board's kinds), `--eng-*` (engaged minutes, blues), `--load-bar`, `--over-bar` (= `--waiting`), `--trend-good`, `--trend-bad` (desaturated), `--day-early` → `--day-late` (the working day's hours), `--warn-text` (dashboard.css; deeper and more saturated than the projects' pastels, light-theme values of their own) | Never a project's color for what is no project (AC-152). Columns: rounded top, a light catch on it, at most 28px wide, the others dimmed while one is chosen; a usual as a dashed line with its label (charts.js). |
| Text on the bookmark color | `#1b1200` | `#markbox .primary`. |
| Picture viewer, find highlight | fixed white on black | `#zoom`, find marks: they sit over any theme. |
| The Boss's crown | `--gold: #e6b93c`, on a light theme `#9a6d00` (tokens.css) | The crown of a project's Boss in the session list; a manager's stays `--muted`. |
| A terminal's icon | `--term-tile: #3a3a3c`, `--term-tile-ink: #ffffff` (style.css) | `.agmark.term`: a shell's row and header, white on a dark gray tile with small round corners, on every theme. |
| Agent words | `.ag-claude`, `.ag-codex` | Mix with `--t-fg` (not raw pastel) so they read on light themes. |
| A row's folder | `oklch(var(--dir-l) var(--dir-c) <hue>)`, the hue from `dircolors.js` (AC-01): L .80 C .085, on a light theme L .62 C .11 | The bar left of a row and of the header's title. Unrelated folders spread evenly over the hue circle; a nested folder near its parent's hue, nearer the deeper; one folder one hue. |

Rules: a new fixed hue needs a meaning not yet in this table; define it once as a token in
`:root` (style.css), never repeat the hex. A fixed hue used as text is mixed with `--t-fg`; check
it on the light theme. Fills carrying white text reach 4.5:1 on their own (do not mix them with
`--t-bg`: on a light theme that washes them out). Shadows and backdrops use `#000` at 35–50%
(`color-mix(in srgb, #000 40%, transparent)`); that is the one raw color allowed everywhere.

### 2.3 Fonts and type scale

Two families: `--ui` (the system's: SF Pro on Apple devices) for chrome at fixed sizes, and
`--term-font` (the theme's font, else Menlo) for the terminal and for what is typed (§4.6) at
`--size`, which the user scales with − and +. Chrome does not scale
with `--size`; a phone gets its own steps (below). Body 14px/1.35.

| Token | Size | Weight | Use |
| --- | --- | --- | --- |
| `--fs-display` | 22px | 600 | The Dashboard's figures (`.tvalue`). 26px only on the sign-in page. |
| `--fs-title` | 15px | 600 | Header title; dialog title; phone footer buttons and row titles. |
| `--fs-body` | 14px | 500 | Footer buttons, menu rows, `.winhead`. |
| `--fs-row` | 13.5px | 500 | List row title (wide); phone group header. |
| `--fs-small` | 13px | 400 | Toast, waiting cards, filter, bookmark bar. |
| `--fs-label` | 12.5px | 600 / 500 | Group header, segment buttons, form hints and errors, chips. |
| `--fs-meta` | 12px | 400 | Secondary lines (`.s`, menu `small`), group state lines, counts, find status. |
| `--fs-micro` | 11px | 400–600 | `kbd`, tabular numbers, the touch footer's captions. Never smaller except badges (9.5–10px). |

Weights `--fw-body` 400, `--fw-ctl` 500, `--fw-head` 600; no 700 in chrome. Line heights
`--lh-tight` 1.2 (badges), `--lh-ui` 1.35 (chrome), `--lh-prose` 1.45 (dialog text). Numbers that
change (counts, sizes, positions) use `font-variant-numeric: tabular-nums`.

### 2.4 Grid, spacing, radii, heights

A 4px grid: `--sp-0` 2 (inside a control only), `--sp-1` 4, `--sp-2` 8, `--sp-3` 12, `--sp-4` 16,
`--sp-5` 20, `--sp-6` 24. A 6px or 10px step left in a rule stays until that rule is next changed
(it becomes 4/8 or 8/12). `--gutter`: 12px wide, 16px on a touch screen.

| Rhythm | Value |
| --- | --- |
| Sidebar and header side padding | 10px wide, 16px on the phone sheet |
| The phone header | 8 px above, between and under its two rows and between its keys, 14 px at the sides (⋯ over the floating buttons' column); ☰, the title block, ✎ and ⋯ on the title row's middle, ✎ as large as ☰ and ⋯ in a column of its own |
| The board | Wider than a phone (terminum-kanban.md AC-105, boardpanel.css): six tracks from 1500 px of board (TODO two, the panel's cards four), three from 1100 (TODO one, the cards two), under that TODO over the panel, both full width; the pool and routines fill their available width with wrapping rows, cards sharing each row with a preferred 240 px minimum, their fixed 44 px add tile after the last card (AC-203); TODO's head and the panel's tabs on one line, their cards from one line; TODO's + New task a text key as tall as the sort keys; a touch screen's head one row (the filters behind Filters) |
| The tablet header | A touch screen 861 px wide or wider: the computer header's layout with 44 px keys, 64 px high: every key (☰, the sections, ✎, Plan, Copy, the quick shell, the views' segment, ⚙) 44 px, centred 28 px from the top with the title row; ✎, Plan and the folder's Copy keys right of the title; the folder line under it (layout.css) |
| The computer header | 68 px high: the title, ✎ and Plan keys (30 px) on the line of its keys, all centred 28 px from the top as the list's and docked Files' heads are; the folder line under it, 7 px from the title's text; the mark, title and folder line 7 px right of the terminal's text, the session's bar (its color: terminum.md AC-01) in the gutter before them |
| Between groups in the list | `--sp-3` (14px on the phone) |
| Sibling controls | 4px (footer list), 8px (forms, dialog actions, header tools) |
| A form | padding 12 (16 on touch); field ↔ field 8; a hint under its field 4; the last field → its buttons 16 (20 on touch) |
| A dialog | padding 16; its text → its buttons 20 |
| The Message history | Wider than 1100 px: the quick filters' rail (232 px, sticky under the head) and the list in a reading column at most 900 px (about 100 characters of the terminal's font; `--rail-w`, `--read-w` of history.css), 24 apart, from the page's left edge, the rest of a wide window left empty; History and Scheduled over the rail, the search field over the list. A rail's row 28 px (44 on touch), its count at its right. A row's head on one line from its time (a column 38 px wide, 84 with its day), the text and what follows under the head's words; narrower or on touch one column, the rail behind Filters, on a phone the project and tasks on a line of their own (history.css) |
| A task's window (New task, Run, a schedule) | its parts 12 apart; Text's head with its keys 4 over the text, as a label; every label, field and group on the form's one edge, a field's text 12 in, a read-only text (the prompt) a field; a task's own window the same inside its framed part, its fields three to a line (two on a phone), its parts (the task, subtasks, comments and history, the comment field) 24 apart |

| Radius | Use |
| --- | --- |
| `--r-xs` 2px | A tag: `kbd`, badges, a menu's row, the closed-session chip; a plate may cut its corners instead (`--chamfer`). |
| `--r-sm` 3px | Every control (a key): buttons, segments, fields, list rows, menu items; on a phone too. |
| `--r-md` 3px | (= `--r-sm`) controls 30–44px. |
| `--r-lg` 4px | A panel: popovers, footer forms, bookmark bar, waiting cards, widgets. |
| `--r-xl` 4px | Dialogs, the View window. |
| `--r-pill` | Pills: chips, `.tsess`. |
| `--blob-a` … `--blob-d` | Every round thing (floating buttons, the touch footer, dots, badges): four uneven radii, one per neighbor; never `50%`. |

| Control | Wide | Phone / coarse |
| --- | --- | --- |
| Header icon button `.icon` | 32 | 44 |
| Footer button `.footbtn` | 36 | 48 |
| Group header button (copy, import, +, ⋯) | 26 | 40 |
| Group header row / toggle | 30 / 28 | 40 / 40 |
| List row `.item` | ≥ 52 | ≥ 60 |
| Segment button | 26 (header `#views` 30) | 34 |
| Form button (footer form, find box) | 32 | 44 |
| Dialog button | 40 | 44 |
| Popover menu item | 34 | 44 |
| Floating button (`#fabs`, `#bottom`) | 40 | 44 |

### 2.5 Icons

- Lucide only, with one exception: a coding agent's own mark (`web/static/agents/claude.svg`,
  `codex.svg`, `opencode.svg`, as `<img>` through `agentMark()` in nav.js; their owners' trademarks,
  outside the licenses: `NOTICE`), beside a row's title and the header's; a plain pane shows
  Lucide's `terminal`. No other brand mark is added without the owner's request.
- Lucide glyphs: inline `<svg class="lu" viewBox="0 0 24 24" aria-hidden="true">` in index.html, or
  `icon(name, size)` from `web/static/icons.js` (Panel: `ui/src/icons.ts`, `ui/src/icons/`). Stroke 2,
  round caps and joins, `currentColor`. Add a new glyph to `ICONS` from lucide-static, never draw one.
- Size by `--s`: 14px inside rows, segments and group headers; 15–16px in footer buttons,
  popovers and icon buttons; 18px in the header's ☰/⋯ and the phone floating buttons. 17px only for
  framed glyphs (rect outlines) beside 18px ones.
- An icon-only button has `aria-label`; a `title` when its meaning is not obvious.

### 2.6 States

| State | Look |
| --- | --- |
| Hover | Ghost buttons get `--chrome-2` fill and `--t-fg` text; never change size or weight. Wrap new hover rules in `@media (hover: hover)` so a tap does not leave them on. |
| Pressed toggle (`aria-pressed="true"`) | `--chrome-2` fill (header tools) or accent mix (segments, §2.1); a text key that is a filter on (`.textkey[aria-pressed="true"]`, a menu's `.pick.on`): the same accent mix, one rule (controls.css), a toggle also sunk (`--m-well`) as the header's. |
| Expanded (`aria-expanded="true"`) | Same as hover, held while open (footer buttons, ⋯, host menu button). |
| Selected (`aria-selected`, `.on`) | Accent mix fill; wide `#views`: accent text and accent edge. |
| Disabled | `opacity: .35–.4; cursor: default`. |
| Focus | `:focus-visible` only: a 2px `--focus` outline 2px off the control (`--focus` is `--ring`; `var(--t-bg)` on an accent-filled key), a field's as a soft glow round it in `--ring` (`--field-focus-edge`), never a line. Never `outline: none` without a replacement. An icon key, and a board's text key or card key, takes no focus from a pointer's press (`pointerKey` in `listparts.js`, in every `iconButton`; a board's text key `textKey`, which also takes the focus from a field so its change is not lost: `kanbanutil.js`'s `button()`, the board page's own `.textkey`s; `web/test/e2e_liveiconkeys.mjs`, `e2e_livetextkeys.mjs`): a later Esc or a closed window lights no ring round it, a menu it opened gives the focus back to what had it; Tab still reaches and rings it. |
| Busy | `.busy` breathing or `Searching…` text; no spinners in the Page. |

### 2.7 Material (`web/static/shapes.css`, shared with the Panel; the grain: `grain.css`, the Page's)

No outline is drawn, no box bows. A surface is told by its fill (§2.1) and two hairlines of light
(`--m-edge`), never a line of color. Tokens (tokens.css; their strengths change on a light theme under `:root.light`):

| Token | What | Where |
| --- | --- | --- |
| `--m-edge` | A surface's edges: top light, bottom shade (inset) | Boxes (with `--shadow-far`), cards, the closed chip, plates. |
| `--m-edge-ctl` | A key's edges, a little stronger, and a 1px drop | Filled buttons: dialog and form actions, footer buttons, segments' track, `.new`, banner and note buttons. |
| `--m-well` | A recess: shade inside the top, a faint inner ring | A pressed key (`:active`), a toggle's track, a tick. |
| `--field-edge`, `--field-focus-edge` | A field's: a soft shade inside its top, no line round it; in focus a soft glow round it in `--ring` | Fields, the find field, a quote shown in a dialog. |
| `--m-matte` | A faint top-lit falloff over a key's fill (a gradient image) | Every filled key, so a fill is never one flat value. |
| `--m-seam` | A bar's lower edge: a dark hairline and a faint light one under it | `.wavebar` headers (Header, below), the list's right edge. |
| `--chamfer` | A plate's corners cut instead of rounded (clip-path polygon) | Tags that are information, never pressed: the session pill, `kbd`. |
| `--grain`, `--grain-opacity` | One 512px tile of monochrome specks laid twice (512 and 571px) | Over the chrome only (grain.css): the list, the header, Files' head, popovers, footer forms, the toast, the floating box; never over the terminal, Files' or View's content, a box that scrolls, or a modal dialog (WebKit then keeps the dialog at its opening scale). Always a raster drawn from grain.svg at the screen's density (grain.js, `data:` URLs; at most 2x and fainter on a phone): the SVG itself is never a background, WebKit re-evaluates its filters on every repaint. Off under `prefers-contrast: more`. |

| Kind | Class | How |
| --- | --- | --- |
| Key (filled button) | the kinds above | `--r-sm`, fill + `--m-matte`, `--m-edge-ctl`; hover one surface step; pressed: `--m-well`. |
| Ghost button | `.icon`, row buttons, menu items | No fill, no edge; hover fill as §2.6. |
| Box | `.box` (popovers, footer forms, dialogs, find box, bookmark bar, waiting cards, toast; Panel `.modal`, `.ctx`) | `background: var(--fill)`, `--r-lg` (dialogs `--r-xl`), `box-shadow: var(--shadow-far)` (which carries `--m-edge`). |
| Field | `.field` (an input, a textarea, or a wrapper label such as `.search`, `.lead`; Panel `.filter`) | A well on `--surface-2` edged by soft shadows only, never a line (no border, outline or ring): `--field-edge`; focus a soft `--ring` glow (`--field-focus-edge`). A drop area's dashed outline shows only while a file is dragged over it. |
| Header | `.wavebar` (`#bar`, `.winhead`, the Panel's header) | `background: var(--fill)`, `--m-seam` under it. The class keeps its name. |
| Blob | `#fabs button`, `#findfab`, the bookmark buttons, `#bottom`, the touch footer's icons | A `--blob-*` radius, its drift and pulse (motion.css). |
| Marks | `.wave.mark`, `.wave.remind` | The wavy bookmark and reminder lines (`--wave-line`). |

The black and white alphas of these tokens are the material's own and the one exception to "no
raw colors" besides shadows (§2.2); colors themselves stay the theme's (§2.1, §2.2).

### 2.8 Motion (`web/static/motion.css`, `press.js`, `pop.js`)

| Token | Value | Use |
| --- | --- | --- |
| `--dur-press` | 60ms | A press. |
| `--dur-hover` / `--dur-out` | 120 / 160ms | Hover in / out, color, ring. |
| `--dur-enter` | 200ms | A box or dialog comes in. |
| `--dur-settle` | 320ms | A blob's pulse, the selected row's settle: after the action. |
| `--dur-pop` / `--dur-focus` / `--dur-leave` | 350 / 80 / 160ms | A window's size on its spring / its blur and fade coming in / its way out. |
| `--dur-row`, `--row-lead`, `--row-step` | 200 / 50 / 25ms | A menu's rows: each comes up, the first after the menu, each next later (five steps at most). |
| `--pop-from`, `--pop-blur` | .3, 10px | A window's size and blur where it starts. |
| `--ease-out`, `--ease-press` | cubic-bezier | Most motion; a press. |
| `--ease-spring` | `linear()` (cubic fallback) | A blob's small overshoot. |
| `--ease-pop`, `--ease-in` | `linear()` (cubic fallback) / cubic-bezier | A window's spring (stiffness 620, damping 26: ~10% past its size, back by 70%); its way out. |

| Moment | What moves |
| --- | --- |
| Any color change | Over `--dur-hover` on every element of the page but the terminal and an icon's insides (they follow their parent). |
| Hover (`(hover: hover) and (pointer: fine)` only) | Color: one surface step. Never the outline or the size (a sweep across a toolbar must stay calm). Rows: fill and their folder bar brighten. Blobs lift 2px and grow 12% on a spring (`--ease-spring`), their icon nods once (a small turn back and forth, `--dur-pop`). |
| Press | A key sinks: `--m-well` for the press, no scale. Blobs squash to .9. |
| Release | Color back. Blobs pulse in their own outline. |
| A window opens or closes (a `.box`: pane, menu, form, toast, dialog; a phone's sheet) | Flies out of what opened it: its origin the press or the focused key (`pop.js`), held to 40 px outside it, so a menu grows out of its button and a dialog in the middle from its side towards it; opened by nothing (a toast), from its middle. From `--pop-from` and `--pop-blur`, in focus within `--dur-focus`, past its size and back on a spring (`--ease-pop`, `--dur-pop`); a menu's rows come up one after another (`--row-step`). Out: back the same way, to `--pop-from`, blurred and faded in `--dur-leave`, still in sight while it goes; its backdrop or shade fades with it. Safari has no `overlay`: a closed dialog stays laid out there, out of sight (`visibility`), so it can go the same way. |
| The shown session changes | Its row's fill settles from the accent, its bar grows in (`.fresh`, once). |
| A session works | Its row's bar pulses in the list, the header's stands still (its color glows and fades, 1.4 s); no hourglass. A state, not motion: nothing moves, so it stays with Reduce Motion. |
| A counter holds a line not looked at | `#askcount`'s counter (askfold.css): its ring's glow pulses slowly, 2 s each way, until its lines are opened, then rests. The page's one blink: it says a task or an agent waits for the human. Still with Reduce Motion. The board's WAIT FOR HUMAN and FAILED tabs pulse the same way while they hold tasks (boardpanel.css). |
| Never | Anything in `#term`, the key bar, what is typed; width, height, position or layout; banners and error text (they show at once); a new loop but the counter's. |

`prefers-reduced-motion: reduce` sets every duration to 0 and turns off scale, translate, pulse and
settle; colors still change. The browser checks run with reduced motion (fake.mjs);
`web/test/e2e_motion.mjs` checks the motion itself.

## 3. Components

Rule: never style by a single `#id` when a sibling of the same kind exists (§1, One look per kind).
Before adding a rule, find the sibling's class and reuse it; add a modifier only for a real
difference.

Every kind has one look, written once in `web/static/controls.css` (loaded after the feature
sheets) from the "components" tokens of `tokens.css`: change a look there and it changes
everywhere. A feature sheet sets a control's place and layout only (its flex, margin, a list's own
`--key-h`), never its fill, edge, radius or size; a container gives its primary verb its hue by
setting `--key-primary-fill` and `--key-primary-ink`, never by a rule of its own.

| Kind | Members (controls.css) | Tokens |
| --- | --- | --- |
| Key (secondary) | dialog and form actions, `.footbtn`, the note's, the sent pane's, `.tochat`, the bookmark bar's text buttons, a reminder's | `--key-h` (32; `--key-h-lg` 36 for the list's foot; 44 touch), `--key-px`, `--key-r`, `--key-fill`, `--key-fill-hover`, `--key-ink`, `--key-weight`; the material's `--m-matte`, `--m-edge-ctl`, pressed `--m-well` |
| Primary key | `.primary` in a dialog, form, find box, note, reminder card; the sign-in | `--key-primary-fill`, `--key-primary-ink` (accent; Ask's, the bookmark's, a reminder's, danger's set by their container) |
| Disabled | any `button:disabled` | `--key-disabled` opacity; flat, never pressed |
| Icon key | `.icon` (header, dialogs' ×, panes, find, quick shell), a group header's +, ⋯, copy, import, clone, the name's pencil, a bookmark row's ×, a waiting card's ×, the steppers | `--icon-key` (30; touch 44), `--icon-key-sm` (24: a thin bar's), `--icon-key-list` (the session list's: 24; touch 40) with `--row-inset` round it on every side (4; touch 8: a group header is the key and its inset, Clone on its row's middle), `--icon-gap` between them, `--icon-ink`; a rule sizes one through `--ik`, never `width` (the kinds' selectors weigh an id); pressed or expanded: `--m-well` |
| Segmented control | `.seg`; `.choices` (a choice whose segments say what each does) | the track `--field-fill` with `--m-groove` and the chosen segment a key, except the sections below |
| Field | `.field`, `.search`, `.filter`, `#findq`, the Panel's `.filter`; a read-only text as `pre.field` (`.runprompt`: RUN's and a schedule's prompt); a quote (`#asktext`, `#marktext`) as its recess | `--field-fill`, `--field-px`, `--field-edge` at rest; `--field-focus-edge` in focus (a soft glow in `--ring` round the same fill: no line, no gradient) |
| Pane | menus, the sent and reminders panes, the bookmarks pane, the find box, the bookmark bar, footer forms, the note, waiting cards | `--pane-shadow` |
| Dialog | `dialog.dlg`, the bookmarks window | Centered on the window, across and down, by the browser's modal placement, never placed by a script: it stays there as the window or a field in it is resized (the bookmarks window keeps View's place). `--dialog-shadow` (a halo that shades the text around it), `--scrim` behind it; the sent and reminders panes are modal over `#panescrim` |
| Dialog size | `dialog.dlg[data-size]`: `ask`, `form`, `write`, `list`, `read`; `data-parent` | dialogsize.css, dlgsize.js | 80% of its parent (the dialog under it, its `data-parent`, else the window) across; `write`, `list`, `read` also down, their one growing part (the text field, the list, the body) taking the rest; Ask grows with its quote on a computer (AC-37); every dialog's `.actions` (its form's last child, never inside what scrolls: a task's window's `#taskacts`) at its foot, sticky, in sight while what is above scrolls; each kind between a floor and a ceiling (terminum.md AC-173 lists them); a new dialog picks its kind, never a width of its own. |
| Full-window box | `div.xbox` round a field, a preview or a `pre` (markup, or `expandable(field)` for one a script makes), its `button.icon.xkey` added by expand.js | expand.css, expand.js | Every box to read or type in a text has one (terminum.md AC-184 lists them); the key in its bottom-right corner, left of a text field's grip, `--ik` 24 (touch 44); `.full` covers the window over its dialog, Esc or the key gives it back; never moves the field, never a box of its own size. |

| Component | Class / markup | CSS | Notes and "do not" |
| --- | --- | --- | --- |
| Footer button | `button.footbtn` > `svg.lu --s:15px` + `span` (label, its tail in `span.more`) | style.css | Same look for all four; a count is `span.count`. Do not add per-id size, color or padding (the icon's color may vary by meaning, e.g. `#marksbtn > svg`). On a touch screen or below 860px: one row of four blobs (48px icon fill, a different `--blob-*` each), the label's first words under each as a caption (`.more` hidden, so the name stays whole), the bookmark count a badge. |
| Footer form | `form.footform.box` + `p.hint` + `p[role=alert]` + `.row` > `button.primary` + Cancel | tmux.css | One open at a time; opens above the footer; primary first, Cancel second; fields `.field`. Error text only in the `role="alert"` line. |
| Header icon button | `button.icon` | style.css | Ghost; its size in §2.4. Pressed or expanded state via `aria-*`, not a class. |
| Segmented control | `div.seg` > `button[aria-pressed]` or `[role=tab][aria-selected]`; `nav.seg` > `a[aria-current="page"]` | style.css, controls.css | Views, Last Lines' choice, a bookmark's kind, the sections, Messages' pages. Text labels (`--fs-label`); icons only where a row has no room for words: a board column's sort (`.colsort`, its segments `--ik` square, each its label and title). A setting's one-of-several where each needs a line on what it does (Auto-Dispatch's How tasks are picked): `fieldset.choicebox` > `legend` ("…: choose one") + `.choices` > `label.choice` (a radio, `.choicetitle`, `.choicetext`), side by side, stacked when narrow; the whole segment takes the press. |
| Sections' switcher | `nav.sections.seg` > `a` (`svg.lu` 15px, `span.word`), drawn by sections.js, as a page imports it, from its one list | controls.css (its look and where words fold), style.css and layout.css (the list's head), msgpage.css | The only way between sections (terminum.md AC-167): first in the top left corner of every page: the session list's head, else the page's `#bar`; a copy in `#bar` while a computer's list is hidden. Words fold by the head's width (a container query through `--word`, `--sx`): all, the shown one's, none; separate matte keys with 4–8px gaps and the current key in the primary colors. Desktop keys are 30px tall, compact icons at least 24px wide. On touch each is at least 44 × 40 with the shown one taking the row's rest. A new section is a line of `SECTIONS`; never a link to a section anywhere else. The list's filter is a `.search.field` folded to an icon key's look until focused or holding words (`:focus-within`, `:placeholder-shown`), then it takes the switcher's room. |
| Popover menu | `div.box[role=menu]` > `button` | tmux.css (`#hostmenu`, `#updmenu`), controls.css (items), style.css (`#menu`) | A dropdown plate: `--fill: var(--chrome-2)`, `--r-lg`, padding 4, `--shadow-far`, no border; items left-aligned, their height in §2.4, `--r-xs`, hover `--surface-4`; destructive item in `--danger-text`, last, set apart by 8px; Esc closes it. A new popover joins the `:is(#hostmenu, #updmenu)` item rules. |
| Settings menu row | `#menu .row` (button or label) with `small` description | style.css | Label left, control right; danger row last with a divider. |
| Dialog, list foot form | `<dialog class="box dlg">` > `form[method=dialog]` > `.dhead` (`h2` title, `button.icon.x` ×) > labels over `.field`s > `.actions` (what is seldom pressed at the left, then from `.fromright` Cancel and the ways on, the primary last; `.danger` on a key that cannot be undone; keys that do not fit on one line wrap to the next, right-aligned, never past the window's edge); a list foot's `form.footform.box` the same inside | controls.css (one rule set for both); feature sheets only for a primary's hue | `--fill: var(--chrome)`, `--r-xl` (a foot form `--r-lg`), padding 16, no border, `--shadow-far`, a dialog's size by its kind (Dialog size, above), a foot form's width ≤ 480px; actions are keys (§2.7), 38px; title `--fs-title` 600; × 32px (44 on a phone) in the corner, as Esc; label `--fs-label` muted; every field `--term-font` at `--size`, padding 10/12, a well (§2.7, soft shadows, no line) on `--surface-2`, `--r-sm`; a quote shown in it (`#asktext`, `#marktext`) as a field on `--t-bg`. The primary in the hue of what opened it (Primary key, above), an irreversible verb's `--danger-fill` (`#confirmbox`, whose question is its title), Ask's `--ask`. Use `askConfirm(text, verb)` (dialogs.js) for every irreversible action. A dialog's keys ("A dialog's keys"): only its ways on are keys; a choice seldom made is words to press (`.linklike`) or an icon key where it applies (a text's Edit in its corner), not one more key in the row. |
| Primary button | `button.primary` | per container | Fill `--accent`, text `--t-bg`, weight 600, `--focus: var(--t-bg)`; other hues: Primary key, above. Make sure no container rule out-ranks it (test the computed fill). |
| Banner | `div[role=status]`: under the header (`#restored`, `#sized`), or over the terminal's top rows in `#over`, taking no room (`#status`, `#stall`: they come and go, and must never resize a pane) | style.css | Full width, 6px 12px, white on a fixed fill (§2.2); a close `.x` when it does not clear itself. |
| Toast | `#toast` via `toast(text, ms)` (toast.js) | style.css | One line when short, wraps when long, never wider than the terminal column minus 32px; 12px under the terminal's top (under the bookmark bar or the Paused chip when one shows; under the header while the terminal is hidden), where the eye is, not over an agent's input; clicks go through it. |
| Tip of the day | `#tip` > `.tiphead` (`h2`, `#tipclose.icon.x`) + `#tiptext` + `.tipacts` keys (tips.js) | foot.css | A computer's only, above the list's tools; a `--surface-3` card with `--r-lg`, `--fs-meta` in `--t-fg` (muted falls under 4.5:1 there), 24px keys; inline icons 13px. |
| Waiting line | `#asks .ask` > `.go` + `.x`; `.ask.sameproj` | style.css, listparts.js (`nameOnce`) | Under the banners at the terminal's top; the ? in `--waiting` on a 9% tint of it, no shadow, the text from the terminal's text edge. On a computer (hover, at least 861 px) a tile as wide as its words, as many on a row as fit, a 1px tinted border and `--r-sm` corners (a FAILED task's in the danger tint), one longer than the row cut by an ellipsis; its project's name only on the first of a run of its tiles; × 22px, faint till hover; the mark's `width` set as well as its basis (WebKit sizes the tile by it). Elsewhere a line across the width with an ellipsis. |
| Limits widget | `#navlimits` > `.limtitle` (`.limscope`) + `.limparts` > `.limpart[.marked][.stale]`; parts of a machine other than the shown session's: a `.limgroup` per machine (`.limhost` + `.limparts`) (navlimits.js) | navlimits.css | A computer's only, in a window over 860 × 520 px, under the list; a `--surface-2` card with `--r-lg`, small muted tabular numbers; the title 12px clear of the parts; a 5px bar, its fill alone in `--ok`, `--waiting` or `--danger`, no other mark on it; every mark in a 14px box from its bars' top; parts on one line share their bars' tops; two columns: a part half the line (the line's 16px gap between two) where half is its room (104px a window and 20px), else the whole line; a machine's name in `--t-fg` 4px over its parts; a stale part faded (terminum-dispatcher.md AC-304). |
| List row | `button.item` (`.pbar`, `.txt` > `.head` (`.idx`, `.agmark`, `.t`) + `.s`, `.st`) | style.css | Title ellipsis, meta line gives way from its end, under the title. Its three lines (title, plan track, meta) are grid rows `.txt` and `.st` share (subgrid), `.st` a 2×2 of fixed cells (`--st-w`); what stands where: `terminum.md` AC-01 "a row's right side". Child rows `.item.child`. |
| Group header | `.grp h2` (dragged by itself: `data-drag`, reorder.js) > `button.toggle`, `.attach`, `.import`, `.new`, `.hostbtn` | style.css, controls.css | The trailing buttons share size, radius and color (controls.css); `.new` is filled as the group's own action. The name keeps 6 characters; the session pill gives way first. |
| Group state | `p.gstate` under a group's name | tmux.css | One look for every state: a 7px blob dot in its severity (failed `--danger`, reconnecting `--waiting`, off and absent `--faint`), then terminumd's words in `--muted`, a failure's in `--danger-text`; a session of the user's tmux on a host that is down takes its host's state. |
| Badge / pill | `.tsess`, `.count`, `#updchip`, `#marksfabn` | style.css, tmux.css, marks.css | Counts: muted 11px tabular; pills 999px. |
| Floating button | `#fabs > button`, `#findfab`, `#splitfab`, `#sentfab`, `#remindfab`, `#marksfab`, `#bottom` | style.css, find.css, marks.css, reminders.css | 44px on touch, blob radius, blurred `--chrome-2`; listed in motion.css's blob rules; one column at the terminal's top right (marks.js `placeFab`), one shape, phase and surface for all: first, set apart, the plan's progress (`#planfab`, planpane.css: round, not a blob, a ring filled to the percent, the percent inside, while the session has a plan), then find, split (a phone's; a computer splits from the header), sent, then set apart the colored ones (bookmarks, reminders: one base rule in marks.css, no glow, never a blink: a still ring or a filled count for attention); never on a split's embedded page; a pane opens beside its button, under it where narrow (`placeBeside`, fabpane.js); waiting cards stand left of the column. Where they float (a phone, a narrow window) every one but `#fabs` folds under `#foldfab` (⟨…⟩, Lucide `chevrons-left-right-ellipsis`, fold.js, fold.css) in find's place, unfolded by a tap for 3 s; it carries the bookmarks' count and the reminders' pink; a selection's Copy, [+] and Ask stand in its place, 44px; `body.scrolling` fades them all while a finger scrolls. There the lines of `#asks` (tasks and agents that need the human) fold into two round counters left of ⟨…⟩ (`#askcount`, askfold.js, askfold.css): FAILED's red, WAIT FOR HUMAN's yellow, none at 0, a ring while one holds a line not looked at, its glow pulsing slowly (§2.8); a tap opens that kind's lines as a sheet at most half the visible height. On the board the same counters stand in its head's row (boardphone.css). The keyboard's button is lit only while the on-screen keyboard is up; with a hardware keyboard it and the hot keys' button are hidden (`body.hwkbd`, onekbd.js). |
| Sheet | `[data-sheet]` (`placeModal`, fabpane.js), and `dialog.dlg` on a phone | sheets.css | Where the buttons float every dialog, pane, menu and list form is centered on the visible screen (`--app-h`), 16px from the sides, at most the visible height less 32px, scrolling inside, over a shade that takes the whole press (`#sheetscrim`, `#panescrim` or `::backdrop`); a computer keeps the placement at its button or pointer. |
| Phone window | `dialog.dlg[data-size]` but `ask`, and a list foot's form, on a screen 600 px wide or narrower | phone.css, phonewin.js | No sheet: it covers what is in sight above the on-screen keyboard (`--app-top`, `--app-h`), edge to edge, no radius, no shadow. One bar at its top, in sight while the rest scrolls: × at the left, the title cut with an ellipsis, its ways on (`.barkeys`: the row's keys from `.fromright`, else after Cancel, else from its primary; Cancel's place is ×'s), 44 px. What is seldom pressed stays a row under the fields. A text field to type in has no full-window key. A question, a menu, a pane and the counters' lines stay sheets; 601 px and wider keeps Sheet and Dialog size. |
| Dragging in the list | `[data-drag]` rows and headers, `.dragging` (the slot), `.dragghost`, `.lifted` | listdrag.css | No grip: the row itself; its slot a dashed outline of its size, its content hidden; a copy follows the pointer with `--shadow-far`; a finger's lift shows before it drags. |
| Splitter | `.splitter[role=separator]` for Sessions, Inbox, Hub, Messages, docked Files and the quick shell | controls.css, splitter.js | A 12px band separates the panes. Show the centered 4 × 44px handle only during a press or drag, rotated on horizontal edges. Keyboard focus outlines the band. Arrow keys move it along its axis, double-click resets. The embedded Panel has its own 6px band. The bookmarks window uses `.mkgrip` (marknav.js). |
| Window head | `.winhead` | style.css | Title 14px/600 left, `.icon` close right. |
| Floating buttons' window | `#markpane`, `#remindpane`, `#sentpane`, `#planpane` > `.pwhead` (`.pwtitle`, its keys, × last) + `.pwbody` + `.pwacts` | panewin.css, `placeWindow` (fabpane.js) | One window as View's (`#filewin`): 12px under the terminal's top, 16px over its end, its right edge 14px left of the floating buttons, 820px wide at most; View's chrome, `--r-xl`, `--shadow-far`; the head as `.winhead` (36px, 24px keys); the text in View's Markdown type (16px, 1.65, 22px in); actions at the foot, the first left, the others right. A sheet on a phone. Find's field is not one. |
| The board | `#app` > the session page's `#nav` (its markup, kept alike by a test; its foot hidden) + `#main` > `#bar.wavebar`, `section#agentbar.railed`, `section#schedbar.railed`, `#board`; `.rail` (a section's name on a 24 px strip at its left, `--surface-2`, `--fs-meta`, read bottom to top; Agent Pool's and Routines' an `h2 > button.railkey[aria-expanded]` with the list's chevron that folds the section to a 28 px strip with `.railsum` and `.railadd`, Task Management's `#railboard` a plain `h2` in `#board`'s grid; boardrail.css, kanbanrail.js); `.addtile` (a block's [+] after its last card); `.textkey` (a key that is no dialog's; TODO's + New task, the list head's + Session (`#navnew`, both pages, navsession.js) and on a phone the list's own (`#adhocsession`, under the sessions while one project is shown, kanbanside.js) a plus icon and a noun, none primary: a primary fill is a dialog's or a form's verb); `.search.field`; `.pick` (a `.key` summary with its arrow over a `.menurows.box`); `#agentbar .agentcard` (`.pbar` in the agent's color, name, kind and effort, `.agstatus` with its lamp, `.agedit`); `.col` > `.colhead` (`.colsort.seg`, a segmented control of two icons, before its count; TODO's `.new` [+] before it, and wider than a phone Find's `.search.field` after TODO's name) + `.cards` > `.card` (`.cid`, `.csev`, `.cagent`, `.cwhen` (when it last changed, in `.cid`'s type), `.crun` (TODO's cards only), `.ctitle`, `.cfoot`, `.cstate`, `.csession`), `.card.picked`; `#newbox`, `#runbox`, `#agentbox`, `#projectbox` (`dialog.dlg`, in the page's type, what is typed for a machine in the terminal's; its tabs General, Agents, Auto-Dispatch, Integration, Memory limits, Archived; the head's cog opens it); `.more` (what a window folds); `.droparea`; `.taskline` in `#asks`; `.taskneed` | kanban.css, controls.css | Keys, fields, menus and dialogs are the kinds above: kanban.css sets their place only, and one size for their words, the task text's (`--fs-body`). Left the list on its surface, right the board: the same two parts and the same width as the session page (`--nav-w`, one memory). A card a `--surface-3` plate with `--m-edge`, its title a list row's type; trouble a group's dot and words; its session the list's own `.item` (nav.js), never a copy. With under 800 px for the board's part its filters stand behind Filters. Under 860px: one column, a swipe from the next (`scroll-snap`), the list a sheet, the head two rows. At 600px and under (boardphone.css, kanbanphone.js): the head one row (☰, the project, the counters, a Find key lit while the board is narrowed, the project's cog), Find and the filters on rows under it while the Find key is pressed; Auto-Dispatch, the agents and the schedules behind one line (`#poolline`) that opens them as a sheet; a column's own keys scroll with its cards. |
| A switch, a tick, a radio and a select's list | `input[type=checkbox][role=switch]` and a `[role=switch]` key's `.track`; `input[type=checkbox]:not([role=switch])`; `input[type=radio]`; `.dropdown` > `.dropdown-option` (dropdown.js, over a `select.field` on the board) | controls.css | A switch turns a feature on or off (Settings' rows, Auto-Dispatch, Paused): a drawn 26 × 14 track in a recess, its knob at the left; on, the track in the accent and the knob at the right; its words before it. A tick says what is included (severities, a filter's rows, sessions to attach): drawn, a recess, checked the accent with its mark; never the platform's. A radio picks one of several (a `.choice`'s): the tick's look, round, chosen the accent with a dot. A select's list is a plate under its key, the highlighted row `--surface-4`, the value it had marked, one not to be chosen dimmed; a coarse pointer keeps the platform's picker. |
| Output widget | `.wg` > `.bar` (name, `.seg` Raw/rendered, Copy) + `.body` (shadow root of a terminal row) | widgets.css | The design code inside the terminal too: the card is a `--surface-1` box with `--r-lg` and `--m-edge`, no border, no grain; the bar on the same surface; tables without frame or column lines, a muted head, rows 6×12px apart by a 7% hairline; Markdown headings apart by space, quotes on a tint, code on `--surface-0`; images on a quiet surface. The Panel's Markdown (`.md-body`) follows the same rules. Markdown's rules are `markdown.css`, adopted by the widgets' shadow roots and linked by the page (the floating windows, Open all): one look on every screen, links in `--link` (the theme's link color, else its ANSI 12, as View's). |
| Panel tree row | `.row` (`.guides`, `.chev`, `.ico`, `.name`, `.size`) | ui/src/style.css | Height `--row`; selection `--bg-sel`; keyboard cursor inset ring. |
| Panel tabs | `.tab` (`.tname`, `.close`), `.tab.active::after` accent bar | ui/src/style.css | Dirty: accent dot in `.close`. |
| Panel buttons, dialogs, menus | `.btn` (`.primary`, `.danger`, `.sm`), `.modal` (`.mhead`: `.mtitle`, `.mx` ×; `.mbtns` 40px), `.ctx .mi` | ui/src/style.css | Same roles and sizes as the Page's; do not invent a third style. |

## 4. Copy

1. **Buttons**: verb + object, sentence case, ≤ 3 words, ≤ 20 characters ("New session", "Add host",
   "Split right", "Copy upgrade command"). A dialog's primary repeats the verb of the question
   ("Remove", "Close"), never "OK" or "Yes".
2. **Tooltips** (`title`): say what happens or what it is, in a sentence fragment; no trailing period;
   do not repeat the label.
3. **Errors**: terminumd's message verbatim where it has one; otherwise what failed and what to do
   ("The Mac does not answer."). Full sentences with a period.
4. **Placeholders**: an example or the field's name; must fit the field at 300px sidebar width.
5. **Names in UI text** (labels, tooltips, errors):

| Thing | Say | Not |
| --- | --- | --- |
| tmux session (a group) | session | workspace, tab |
| tmux window (a row) | window | tab (except "tab's panes" in code comments) |
| tmux pane | pane | split, terminal |
| Another computer over ssh | host | server, remote, machine |
| The user's default tmux server | your tmux | system tmux, plain tmux |
| terminum's own tmux server | terminum's tmux | private server (allowed in docs) |
| Showing a session of the user's tmux | attach (detach) | import, add |
| This computer | this Mac | local, localhost |

6. **Fonts by role**: dialogs, footer forms, the find box and waiting cards use `--term-font` at
   `--size` (tmux.css; popups follow the terminal's size), fields too: the viewport's
   `maximum-scale=1` keeps iOS from zooming in on a field below 16px. Chrome
   (header, list, menus, footer buttons, banners, toast) uses `--ui` at the §2.3 scale. A new
   popup follows the first rule.
7. **Machine text**: a field for a command, a path, a name, a cron line or a search carries
   `autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false"` (a project's language
   keeps its capital), asking Smart Dashes and Smart Quotes to leave `--` and `"` alone (a page test holds it). A
   command line, where they are syntax, also takes `asTyped` (astyped.js): a browser may substitute anyway. Prose
   (a title, Markdown) keeps them.

## 5. Adding UI

1. Find the closest existing component in §3 and its class; reuse it unchanged if possible.
2. Markup in `index.html` (static) or built in a module with `el()`/`icon()`; ids as §1.
3. CSS in the file that owns the area (style.css: shell, list, header, terminal; layout.css: the
   phone's drawer, the views and Files docked beside the terminal; tmux.css:
   terminum's additions, forms, dialogs; marks.css, find.css, widgets.css: their features;
   shapes.css: the material by kind; grain.css: where the grain lies). Respect the 500-line cap; split by feature, not by squeezing.
4. Tokens only (§2); no new font size, radius or height outside the scales.
5. Phone: add the finger size (§1, §2.4) in controls.css's `max-width: 860px` block.
6. States: hover, focus-visible, pressed/expanded, disabled; `aria-*` drives them.
7. Copy per §4; add the words to the spec's scenario first when behavior changes (CLAUDE.md §7).

## 6. Change checklist

A UI change is done only when every line it can affect holds; say in the delivery which
screenshots you looked at. A copy-only change needs §4 and one screenshot.

- [ ] Screenshot of the changed area **next to its siblings**: same height, padding, radius, fill,
      edge, font, icon size and alignment.
- [ ] Chromium **and** WebKit, at 1400×900 and 390×844 (touch), from `web/test/fake.mjs`.
- [ ] No new 1px border: space or a surface step instead (§2.1); no colored stripe along a rounded box's side (§1); a new box, field or header uses
      its shape class (§2.7); new motion uses the tokens, stays out of the terminal and has the
      reduced-motion switch (§2.8).
- [ ] A dark and a light theme (in `openPage`'s `hook`, answer `sub` with `say({ t: "theme", sid: m.id, theme: { ...THEME, bg: "#ffffff", fg: "#1f2328", dark: false } })`): text and fixed hues readable
      (≥ 4.5:1 for text, ≥ 3:1 for icons and edges).
- [ ] Touch targets as §1 on the phone (measure `getBoundingClientRect`, not the CSS).
- [ ] Keyboard: reachable by Tab, visible focus ring, Esc closes popovers and forms.
- [ ] Hover, pressed, expanded and disabled states; no hover left on after a tap.
- [ ] Long text: a long session/host name, a long error and toast, a 300px and a 640px sidebar;
      nothing overflows the viewport or covers what it should not.
- [ ] Empty and error states (no sessions, no bookmarks, a failed host, terminumd's refusal).
- [ ] `--size` at 10 and 20: forms, their fields and dialogs follow it, on a touch screen too.
- [ ] Banners, waiting cards, toast and find box shown together do not overlap.
- [ ] No new raw hex outside §2.2 in the changed lines (a hex you touch becomes its token); no rule styling one `#id` where a sibling class exists.
- [ ] Files ≤ 500 lines; `node web/test/e2e_all.mjs` and, for the Panel, `cd ui && node test/e2e_panel.mjs` pass.

Automated layout checks (Chromium and WebKit, both sizes): `web/test/e2e_look.mjs` (a dialog's
primary fill differs from Cancel's; a group header's buttons share size, radius and color; on a
phone every button of the list, a form, the header and the menu ≥ 40px, a segment ≥ 34px; a long
toast stays on the screen; a waiting card covers neither banners nor the find button) and
`web/test/e2e_tmux.mjs` (footer buttons share computed look, a phone's blobs differ and none is
round; form font sizes follow `--size`; keys carry the material's edges, fields a well, no wave clip), `web/test/e2e_motion.mjs` (a popover and a dialog pop in
and out, a color changes over frames, a pressed key sinks, a blob pulses, the selected row settles, nothing moves in the terminal or with
reduced motion), `web/test/e2e_switches.mjs` (every switch the same drawn track, on in the accent; a tick a drawn 16px square). A new kind of control adds its check there. The other e2e checks test
behavior, not look.
