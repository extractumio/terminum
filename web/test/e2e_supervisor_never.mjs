// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-213: the facts tied to never lines follow the owner's edits of the list, checked from e2e_supervisor.mjs.
import { check, until } from "./check.mjs";
import { shot } from "./fake.mjs";

export const CHECKS = [{ detector: "flow.main_red", fact: "The target is red" },
  { detector: "arch.migration_edited", fact: "An existing migration file is edited" }];
const LOSE = "Lose user data.", RED = "Leave main red.";
// an import may hold a line with spaces around it
export const NEVER = { never: [LOSE, ` ${RED} `], never_checks: { "arch.migration_edited": LOSE, "flow.main_red": ` ${RED} ` } };
const GONE = "Its rule left the never list: choose another, or Save unties this fact.";

/** Edits the never list in the saved project's tab, saves, and reads what each fact is tied to then. */
export async function neverTies(page, panel, calls, suffix) {
  const box = panel.locator('[data-section="Project charter"]');
  if (!await box.evaluate((node) => node.open)) await box.locator(":scope > summary").click();
  const list = panel.getByLabel("Never list, one rule per line");
  const [red, edited] = CHECKS.map(({ fact }) => panel.getByLabel(fact));
  const gone = box.getByText(GONE, { exact: true }).filter({ visible: true });
  const puts = () => calls.filter(({ method, suffix }) => method === "PUT" && suffix === "/settings");
  const save = async () => {
    const before = puts().length;
    await page.click("#supervisorok");
    await until(() => puts().length > before);
    await page.locator("#projectbox:not([data-busy])").waitFor();
    return puts().at(-1).body.settings.charter;
  };
  check("AC-213 the tab shows the never line each fact is tied to",
    await edited.inputValue() === LOSE && await red.inputValue() === RED && await gone.count() === 0);
  const untouched = await save();
  check("AC-213 Save keeps a list and its ties the owner did not touch as they are",
    JSON.stringify([untouched.never, untouched.never_checks]) === JSON.stringify([NEVER.never, NEVER.never_checks]));
  await list.evaluate((node) => { node.focus(); node.setSelectionRange(0, 0); });
  await page.keyboard.type("Never ");
  check("AC-213 a fact follows its never line as the owner rewrites it",
    await edited.inputValue() === `Never ${LOSE}` && await red.inputValue() === RED && await gone.count() === 0);
  const renamed = await save();
  check("AC-213 Save keeps the fact tied to the rewritten line",
    renamed.never[0] === `Never ${LOSE}` && renamed.never_checks["arch.migration_edited"] === `Never ${LOSE}`
    && renamed.never_checks["flow.main_red"] === RED && !(await panel.locator("#supervisorsaveerror").isVisible()));

  await list.fill(RED);
  check("AC-213 a fact whose never line was removed says so at once, the other keeps its own",
    await gone.count() === 1 && (await edited.locator("option:checked").textContent()) === `Never ${LOSE} (not in the never list)`
    && await red.inputValue() === RED);
  await shot(page, `supervisor-never-${suffix}`);
  await list.fill(`Never ${LOSE}\n${RED}`);
  check("AC-213 the removed line typed again keeps its tie", await gone.count() === 0 && await edited.inputValue() === `Never ${LOSE}`);
  await list.fill(RED);
  const removed = await save();
  check("AC-213 Save unties the fact whose never line was removed",
    JSON.stringify(removed.never_checks) === JSON.stringify({ "flow.main_red": RED }) && await edited.inputValue() === "" && await gone.count() === 0);

  const LONGER = `${RED} Ever.`, typed = async (list_, tied, keys) => {
    await list.fill(list_);
    await red.selectOption(tied);
    await list.evaluate((node) => { node.focus(); node.setSelectionRange(node.value.length, node.value.length); });
    for (const key of keys) await page.keyboard.press(key);
  };
  await typed(`${RED}\n${LONGER}`, LONGER, [...Array(6).fill("Backspace"), "!"]);
  check("AC-213 a fact stays with its line while the line reads as another one",
    await list.inputValue() === `${RED}\n${RED}!` && await red.inputValue() === `${RED}!` && await gone.count() === 0);
  await typed(`${LOSE}\n${RED}`, RED, []);
  await list.evaluate((node) => node.setSelectionRange(0, 0));
  await page.keyboard.press("Enter");
  check("AC-213 a line added above keeps every tie", await red.inputValue() === RED && await gone.count() === 0);
  await typed(RED, RED, []);
  await list.evaluate((node) => node.setSelectionRange(0, 0));
  await page.keyboard.insertText(`${RED}\n`);
  await list.evaluate((node, at) => node.setSelectionRange(at, at), RED.length);
  await page.keyboard.type("!");
  check("AC-213 a fact stays with its line when a copy put above it is edited",
    await list.inputValue() === `${RED}!\n${RED}` && await red.inputValue() === RED && await gone.count() === 0);
  await typed(`${LOSE}\n${RED}`, RED, []);
  await list.fill(`${LOSE}\nAnother rule.`);
  check("AC-213 a list replaced whole passes no tie to the line in its place",
    await gone.count() === 1 && await red.inputValue() === RED);
  await typed(`${LOSE}\n${RED}`, RED, []);
  await list.evaluate((node, at) => node.setSelectionRange(at, node.value.length), LOSE.length);
  await page.keyboard.press("Delete");
  const left = await gone.count();
  await page.keyboard.insertText(`\n${RED}`);
  await page.keyboard.type("!");
  check("AC-213 a removed line put back is tied again and followed", left === 1
    && await red.inputValue() === `${RED}!` && await gone.count() === 0);

  await typed(RED, RED, []);
  await panel.getByLabel("Project type").selectOption("prototype");
  await panel.getByRole("button", { name: "Fill settings draft" }).click();
  check("AC-213 a template's list takes no tie of the line it replaced", await list.inputValue() !== RED
    && await gone.count() === 1 && (await red.locator("option:checked").textContent()) === `${RED} (not in the never list)`);
}
