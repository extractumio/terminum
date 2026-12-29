// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-240: what the Supervisor decided without the owner, and what waits on the board, checked from e2e_supervisor.mjs.
import { check, until } from "./check.mjs";
import { ORIGIN, shot, spyCopies } from "./fake.mjs";

const IDLE = "Nothing changes if you do nothing.";
const LIMIT = "A check keeps its settings: tasks that wait for you longer than usual";
const PAUSED = "Not stopped: the run of API-2";
const DRIFT = "Kept under watch: 2 sessions that work unlike the others";
const WROTE = "On its card, API-9, you wrote: “Look at it next week”.";
export const COPIED = "/retro claude/s1 codex/s2";

/** Terminumd's list: 52 entries, the newest three with every kind of key, 50 at a time. */
export function takenFixture(at) {
  const entry = (id, title, keys, more = {}) => ({ id, title, at, happened: `On 2026-09-21, a check found something about ${title}.`,
    decided: `Nothing was changed. ${IDLE}`, keys, chosen: null, chosen_at: null, came: null, gone: null, ...more });
  let entries = [
    entry(152, LIMIT, [
      { id: "do", label: "Make this change", next: "The check uses the new settings from its next look.", act: "press", recommended: false },
      { id: "found", label: "See what was found", next: "Opens the finding this came from, with its numbers.", act: { open: "/supervisor/?project=api&signal=0#signal-0" }, recommended: false }]),
    entry(151, PAUSED, [
      { id: "open", label: "Open API-2", next: "Opens the task, where Give up stops its run.", act: { open: "/kanban/API-2" }, recommended: false },
      { id: "breaker", label: "Let this check act again", next: "Opens the check on this screen.", act: { open: "/supervisor/?project=api#breaker-5" }, recommended: false }]),
    entry(150, DRIFT, [
      { id: "copy", label: "Copy the command that finds the cause", next: "Paste it into a Claude Code session of this project.", act: { copy: COPIED }, recommended: true }], { came: WROTE }),
    ...Array.from({ length: 49 }, (_, i) => entry(149 - i, `Older entry ${i + 1}`, [], i ? {} : { gone: "The check has other settings since." })),
  ];
  let refusals = 1;
  const page = (before = Infinity) => {
    const rest = entries.filter((e) => e.id < before), shown = rest.slice(0, 50);
    return { entries: shown, next: rest.length > 50 ? shown.at(-1).id : null };
  };
  return {
    screen: () => ({ taken: page(), decisions: [{ task: "API-41", title: "Delete the old store?" }] }),
    /** The answer to a request of the list or of a press, none for another address. */
    answer(suffix, method, query, body) {
      if (suffix === "/decided") return [page(Number(query.get("before")))];
      if (suffix !== "/decided/152" || method !== "POST") return null;
      const said = entries.find((e) => e.id === 152).keys.find((k) => k.id === body.key);
      if (Object.keys(body).sort().join() !== "key,next" || body.next !== said?.next) return [{ error: "The press did not say what its key does next." }, 400];
      if (refusals-- > 0) return [{ error: "The check has other settings since. Read it again." }, 400];
      entries = entries.map((e) => e.id !== 152 ? e : { ...e, chosen: e.keys.find((k) => k.id === body.key).label, chosen_at: at,
        came: "The change is made.", keys: [] });
      return [{ ok: true }];
    },
  };
}

const fits = (node) => document.documentElement.scrollWidth <= innerWidth
  && [...node.querySelectorAll(".sv-choices .textkey")].every((k) => !("ontouchstart" in window) || k.getBoundingClientRect().height >= 44);

export async function checkTaken(page, suffix) {
  const reports = page.locator("#sv-reports"), list = page.locator("#sv-decided");
  check("AC-240 the list of decisions stands open with how many it holds",
    await list.evaluate((node) => node.open) && await list.locator(":scope > summary").textContent() === "Decided without you (50+)");
  await reports.getByText("Decisions waiting (1)", { exact: true }).click();
  check("AC-240 a question that still waits is linked to its card by its title",
    await reports.getByRole("link", { name: "API-41 · Delete the old store?", exact: true }).getAttribute("href") === "/kanban/API-41");
  const entry = (title) => list.locator("details").filter({ has: page.locator("summary", { hasText: title }) });
  const limit = entry(LIMIT);
  await limit.locator("summary").focus();
  await limit.locator("summary").press("Enter");
  const make = limit.getByRole("button", { name: "Make this change", exact: true });
  await until(() => limit.getByText(IDLE, { exact: false }).isVisible());
  check("AC-240 an entry says what happened, what is decided, and what each key does next",
    await limit.getByText("a check found something", { exact: false }).isVisible() && await limit.getByText(IDLE, { exact: false }).isVisible()
    && await limit.getByText("The check uses the new settings from its next look.", { exact: true }).isVisible()
    && await make.evaluate((node) => document.getElementById(node.getAttribute("aria-describedby"))?.textContent) === "The check uses the new settings from its next look."
    && await limit.getByRole("link", { name: "See what was found" }).getAttribute("href") === "/supervisor/?project=api&signal=0#signal-0");
  check("AC-240 an open entry fits the screen and its keys fit a finger", await limit.evaluate(fits));
  await shot(page, `supervisor-decided-${suffix}`);
  await make.click();
  check("AC-240 a press that is refused says why at the entry and leaves its keys",
    await until(() => limit.getByRole("alert").getByText("The check has other settings since. Read it again.", { exact: true }).isVisible())
    && await make.isEnabled());

  await list.getByRole("button", { name: "More", exact: true }).click();
  check("AC-240 More lists the older entries, and the focus goes to the first of them",
    await until(async () => await list.locator(":scope > summary").textContent() === "Decided without you (52)")
    && await entry("Older entry 48").locator("summary").evaluate((node) => node === document.activeElement)
    && await list.getByRole("button", { name: "More", exact: true }).isHidden());

  await make.click();
  await until(() => limit.locator("summary").getByText("You chose “Make this change”", { exact: false }).isVisible());
  check("AC-240 an answer closes the entry: it says what was chosen and what came of it, without keys, and stays listed",
    await until(() => limit.getByText("The change is made.", { exact: false }).isVisible())
    && await limit.locator(".sv-choices").count() === 0
    && await until(() => limit.locator("summary").evaluate((node) => node === document.activeElement)));
  check("AC-240 what More had listed stays listed after the press",
    await until(async () => await list.locator(":scope > summary").textContent() === "Decided without you (52)"));

  const drift = entry(DRIFT);
  await drift.locator("summary").click();
  check("AC-240 the owner's words on the card of before stand on an entry that is still open",
    await until(() => drift.getByText(WROTE, { exact: true }).isVisible()) && !(await drift.textContent()).includes("you chose"));
  await spyCopies(page);
  await drift.getByRole("button", { name: "Copy the command that finds the cause (recommended)", exact: true }).click();
  check("AC-240 a key that copies says what it copied",
    await until(() => drift.getByRole("status").getByText("Copied", { exact: false }).isVisible())
    && await page.evaluate(() => window.copied.at(-1)) === COPIED);
  const older = entry(/^Older entry 1 ·/);
  await older.locator("summary").click();
  check("AC-240 an entry whose ground moved says so and offers no key that would press",
    await until(() => older.getByText("The check has other settings since.", { exact: true }).isVisible()) && await older.locator(".sv-choices").count() === 0);
  for (const panel of [limit, drift, older]) await panel.locator("summary").click();
}

/** While its breaker is open, the paused entry's key opens it in Diagnostics and history. */
export async function checkBreakerKey(page) {
  const paused = page.locator("#sv-decided details").filter({ has: page.locator("summary", { hasText: PAUSED }) });
  await paused.locator("summary").click();
  await page.locator("#sv-history").evaluate((node) => { node.open = false; });
  await paused.getByRole("link", { name: "Let this check act again" }).click();
  check("AC-240 AC-247 the paused check's key opens it on this screen, in focus",
    await until(() => page.locator("#breaker-5").evaluate((node) => node.open && node.closest("#sv-history").open
      && node.querySelector("summary") === document.activeElement)));
  await paused.locator("summary").click();
}

/** An entry's Open the settings: the project's window on the named tab, on another project's board too. */
export async function checkSettingsLink(page) {
  await page.goto(`${ORIGIN}/kanban/?settings=api&tab=supervisor`);
  check("AC-240 a settings link opens the project's window on its tab and leaves the address",
    await until(() => page.isVisible("#supervisorpanel")) && !new URL(page.url()).search.includes("settings"));
  await page.goto(`${ORIGIN}/kanban/?settings=gone&tab=supervisor`);
  check("AC-240 a settings link of a deleted project says so",
    await until(() => page.getByText("That project is not on the board any more.").isVisible()));
}
