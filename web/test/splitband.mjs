// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// AC-70, AC-88, AC-135, AC-151, AC-267, AC-311. Measure the painted handle inside the band while held.
import { check } from "./check.mjs";

export async function checkBand(page, selector, ac) {
  const grip = page.locator(selector);
  const read = () => grip.evaluate((el) => {
    const b = el.getBoundingClientRect(), c = getComputedStyle(el), handle = getComputedStyle(el, "::after");
    const horizontal = el.getAttribute("aria-orientation") === "horizontal";
    const shown = handle.content !== "none" && handle.content !== "normal";
    const width = parseFloat(handle.width), height = parseFloat(handle.height);
    return { shown, band: horizontal ? b.height : b.width, filled: c.backgroundImage !== "none" || c.backgroundColor !== "rgba(0, 0, 0, 0)",
      centered: Math.abs(2 * parseFloat(handle.marginLeft) + width - b.width) < 1 &&
        Math.abs(2 * parseFloat(handle.marginTop) + height - b.height) < 1,
      sized: horizontal ? width === 44 && height === 4 : width === 4 && height === 44 };
  });
  const b = await grip.boundingBox();
  if (selector === "#navgrip") {
    const between = await grip.evaluate((el) => {
      const band = el.getBoundingClientRect();
      return band.left === document.getElementById("nav").getBoundingClientRect().right &&
        band.right === document.getElementById("main").getBoundingClientRect().left &&
        document.elementFromPoint(band.left + band.width / 2, band.top + 10) === el;
    });
    check("AC-135 the band fills the gap from the top of the list", between);
  }
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  const hover = await read();
  await page.mouse.down();
  const held = await read();
  await page.mouse.up();
  const released = await read();
  check(`${ac} ${selector} a 12px band with a centered indicator only during a press`,
    hover.band === 12 && hover.filled && !hover.shown && held.shown && held.centered && held.sized && !released.shown,
    JSON.stringify({ hover, held, released }));
}
