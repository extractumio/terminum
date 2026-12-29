// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// terminum-boss.md AC-320 on the page against a fake terminumd (fake.mjs), wide and on a phone: the Boss tab holds the
// constitution in five parts, each terminum's text until the owner writes it; Save sends what was changed alone; what
// terminumd refuses is said there and nothing typed is lost, by a refusal, another window's save, or a closed window.
import { check, runningIn, until } from "./check.mjs";
import { constitutionOf, openTab } from "./e2e_boss.mjs";
import { LIGHT, pause, shot, SIZES } from "./fake.mjs";

const TITLES = "Persona and tone,Goals and nevers,What stays the owner's,Standing rules,How the owner works";
const TOO_LONG = "The constitution holds 6214 words: at most 6000 are kept.";
const ELSEWHERE = "The constitution was saved in another window meanwhile. What you typed is still here: read the other parts, then save again.";

const read = (page) => page.evaluate(() => {
  const box = document.querySelector("#bosspanel details.more"), shown = (e) => !!e?.offsetWidth, key = (name) => [...box.querySelectorAll(".actions button")].find((b) => b.textContent === name);
  const fields = [...box.querySelectorAll("textarea:not([readonly])")], theirs = box.querySelector("textarea[readonly]"), win = document.getElementById("projectbox");
  return { summary: box.querySelector("summary").textContent, open: box.open, titles: [...box.querySelectorAll(".fieldrow label")].map((l) => l.firstChild.textContent.trim()).join(),
    own: [...box.querySelectorAll(".fieldrow label span")].map((s) => s.textContent), texts: fields.map((f) => f.value), theirs: theirs?.value ?? "", theirsNamed: theirs?.getAttribute("aria-label") ?? "", wide: win.scrollWidth <= win.clientWidth + 1 && document.documentElement.scrollWidth <= innerWidth,
    labelled: fields.every((f) => f.labels.length === 1), ink: fields.every((f) => getComputedStyle(f).color !== getComputedStyle(f.labels[0]).color), says: box.querySelector(".actions [role=status]").textContent, error: shown(box.querySelector("[role=alert]")) ? box.querySelector("[role=alert]").textContent : "",
    save: !key("Save text").disabled, drop: shown(key("Discard changes")), least: key("Save text").getBoundingClientRect().height };
});

async function theText(browser, name, size, device) {
  const at = `(${name} ${size})`, phone = !!device.isMobile;
  let kept = constitutionOf({}), refuse = null;
  const state = { constitution: (body) => {
    if (!body) return [kept];
    if (refuse) return [{ error: refuse }, 400];
    if (body.rev !== kept.rev) return [{ error: ELSEWHERE }, 400];
    const written = { ...Object.fromEntries(kept.parts.filter((p) => p.written).map((p) => [p.key, p.text])), ...body.parts };
    return [kept = constitutionOf(Object.fromEntries(Object.entries(written).filter(([, text]) => text.trim())), kept.rev + 1)];
  } };
  const f = await openTab(browser, device, state), { page, asked } = f;
  const field = (key) => page.locator(`#boss-${key}`), saves = () => asked.filter((a) => a[1] === "constitution").map((a) => a[2]);
  const save = async (n) => { await page.click("#bosspanel .actions >> text=Save text"); await until(() => saves().length === n, 3000); await pause(page, 80); };
  try {
    await until(async () => (await read(page)).texts.length === 5, 3000);
    const folded = await read(page);
    await page.click("#bosspanel summary:has-text('Constitution')");
    const first = await read(page);
    check(`AC-320 ${at} the Boss tab holds the constitution in five parts, terminum's text in each, folded until asked for`,
      !folded.open && first.open && first.titles === TITLES && first.own.every((o) => o === "· terminum's text") && first.texts[1] === "Mission: bills that are right." && first.labelled && first.ink, JSON.stringify(first));
    check(`AC-320 ${at} it says how many words of 6,000 it holds; nothing to save yet`, / of 6,000 words$/.test(first.says) && !first.save && !first.drop, first.says);
    check(`AC-320 ${at} it fits its window${phone ? ", its keys a finger's size" : ""}`, first.wide && (!phone || first.least >= 40), JSON.stringify([first.wide, first.least]));
    await shot(page, `boss-constitution-${name}-${size}`);

    await field("rules").fill("1. Restate it in one line.\n2. Object once.");
    const typed = await read(page);
    check(`AC-320 ${at} a changed part waits for Save, and the tab says so`, typed.save && typed.drop && typed.says === "Not saved yet", JSON.stringify(typed));
    await save(1);
    const saved = await read(page);
    check(`AC-320 ${at} Save sends the part that was changed alone, over the text it was made on; it is the owner's then`,
      JSON.stringify(saves()) === JSON.stringify([{ rev: 0, parts: { rules: "1. Restate it in one line.\n2. Object once." } }]) && saved.own.join("|") === "· terminum's text|· terminum's text|· terminum's text||· terminum's text" && !saved.save && / words$/.test(saved.says), JSON.stringify(saves()));

    refuse = TOO_LONG;
    await field("works").fill("By night.");
    await save(2);
    const refused = await read(page);
    check(`AC-320 ${at} over the limit terminumd's words stand in the tab, and what was typed stays to be cut`, refused.error === TOO_LONG && refused.texts[4] === "By night." && refused.save, JSON.stringify(refused));
    await shot(page, `boss-constitution-refused-${name}-${size}`);

    refuse = null;
    kept = constitutionOf({ rules: "1. Another window's.", persona: "Another window's." }, 5);
    await save(3);
    const both = await read(page);
    check(`AC-320 ${at} saved in another window meanwhile: said, its text shown, what was typed here still there`, both.error === ELSEWHERE && both.texts[0] === "Another window's." && both.texts[3] === "1. Another window's." && both.texts[4] === "By night.", JSON.stringify(both));

    // closed with a text not saved, and opened again
    await page.keyboard.press("Escape");
    await page.waitForSelector("#projectbox:not([open])", { state: "attached" });
    await page.click("#projectcog");
    await page.click("#projectboss");
    await until(async () => (await read(page)).says === "Not saved yet", 3000);
    const again = await read(page);
    check(`AC-320 ${at} a window closed on a text not saved has it still when it opens again`, again.texts[4] === "By night." && again.texts[0] === "Another window's." && again.save, JSON.stringify(again));
    if (!again.open) await page.click("#bosspanel summary:has-text('Constitution')");
    await save(4);
    check(`AC-320 ${at} saved then, over what the other window saved`, JSON.stringify(saves().at(-1)) === JSON.stringify({ rev: 5, parts: { works: "By night." } }) && (await read(page)).own[4] === "", JSON.stringify(saves().at(-1)));

    // the same part, saved by the other window while this one was closed on its own text
    await field("works").fill("By day.");
    await page.keyboard.press("Escape");
    await page.waitForSelector("#projectbox:not([open])", { state: "attached" });
    kept = constitutionOf({ persona: "Another window's.", works: "At noon." }, 9);
    await page.click("#projectcog");
    await page.click("#projectboss");
    await until(async () => (await read(page)).theirs !== "", 3000);
    const clash = await read(page);
    if (!clash.open) await page.click("#bosspanel summary:has-text('Constitution')");
    check(`AC-320 ${at} a part another window saved while other words were typed here shows both, before any Save`, clash.texts[4] === "By day." && clash.theirs === "At noon." && clash.theirsNamed === "How the owner works, as another window saved it" && clash.save && clash.wide, JSON.stringify(clash));
    await page.locator("#bosspanel button:has-text('Use this one')").scrollIntoViewIfNeeded();
    await shot(page, `boss-constitution-both-${name}-${size}`);
    await page.click("#bosspanel button:has-text('Use this one')");
    const took = await read(page);
    check(`AC-320 ${at} the other window's text can be taken; nothing is left to save`, took.texts[4] === "At noon." && took.theirs === "" && !took.save && saves().length === 4, JSON.stringify(took));

    await field("persona").fill("");
    await save(5);
    const back = await read(page);
    check(`AC-320 ${at} a part left empty goes back to terminum's text`, back.texts[0] === "Be short and plain." && back.own[0] === "· terminum's text", JSON.stringify(back.texts));
    await field("goals").fill("Mine.");
    await page.click("#bosspanel .actions >> text=Discard changes");
    const dropped = await read(page);
    check(`AC-320 ${at} Discard changes puts back what stands`, dropped.texts[1] === "Mission: bills that are right." && !dropped.save && !dropped.drop && saves().length === 5, JSON.stringify(dropped));
    f.say({ t: "boardtheme", theme: LIGHT });
    await pause(page, 300);
    await shot(page, `boss-constitution-light-${name}-${size}`);
    check(`AC-320 ${at} no error on the page`, f.errors.length === 0, f.errors.join());
  } finally { await f.close(); }
}

export async function webBossConstitution(browser, name) {
  for (const [size, device] of SIZES) {
    runningIn(`${name} ${size}`);
    await theText(browser, name, size, device);
  }
}
