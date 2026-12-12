// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Web addresses and file paths in terminal text (AC-52): which one a click is on, and the
// absolute path a printed path names. Pure functions; the page decides what opening means.

// Extensions a printed name is taken as a file by when it has no slash.
const EXTENSIONS = new Set(`
  md markdown txt rst adoc log csv tsv json jsonc json5 yaml yml toml ini cfg conf env properties xml plist
  html htm css scss sass less svg js mjs cjs jsx ts mts cts tsx vue svelte astro
  py pyi rb php pl pm lua r jl go rs c h cc cpp cxx hpp hh m mm swift kt kts java scala clj ex exs erl hs ml
  cs fs vb dart zig nim sh bash zsh fish ps1 bat cmd sql graphql gql proto tf hcl nix lock gradle mk cmake
  dockerfile png jpg jpeg gif webp ico bmp tiff pdf ipynb patch diff
`.trim().split(/\s+/));
const NAMED = new Set(["Makefile", "Dockerfile", "Gemfile", "Rakefile", "Procfile", "LICENSE", "README", "CHANGELOG", "Justfile"]);

const URL_RE = /\bhttps?:\/\/[^\s<>"'`]+/g;
const PATH_RUN = /[\w.~/@+\-%=,:]+/g;      // what a printed path is made of (no spaces, quotes or brackets)
// before an absolute path, a scheme that names this host's file: Codex's "sandbox:/mnt/data/a.mp4"
// (its file is on the host Codex runs on), "file:/x"
const SCHEME = /^(?:sandbox|file):(?=\/[^/])/;
const TRAIL = /[.,;:!?)\]}>'"`]+$/;           // sentence punctuation after an address or a path

/** Every web address and file path in `text`, in order: {kind: "url"|"path", value, line?,
 *  start, end}, where start..end is the text that names it (a path with its line number). The
 *  page underlines these and opens the one clicked, so the two never disagree. */
export function tokens(text) {
  const found = [];
  for (const m of text.matchAll(URL_RE)) {
    const value = m[0].replace(TRAIL, "");
    found.push({ kind: "url", value, start: m.index, end: m.index + value.length });
  }
  const urls = [...found];
  for (const m of text.matchAll(PATH_RUN)) {
    const a = m.index, b = a + m[0].length;
    if (urls.some((u) => a < u.end && b > u.start)) continue;
    const trimmed = m[0].replace(TRAIL, "");
    let word = trimmed.replace(/^[:=,]+/, "").replace(SCHEME, "");
    const start = a + trimmed.length - word.length, end = start + word.length;
    let line = null;
    const at = word.match(/^(.*?):(\d+)(?::\d+)?$/);           // path:line or path:line:col
    if (at) { word = at[1]; line = Number(at[2]); }
    if (!looksLikePath(word)) continue;
    found.push(line ? { kind: "path", value: word, line, start, end } : { kind: "path", value: word, start, end });
  }
  return found.sort((x, y) => x.start - y.start);
}

/** The web address or file path at `offset` of `text`, or null: {kind: "url"|"path", value, line?}. */
export function tokenAt(text, offset) {
  const t = tokens(text).find((k) => offset >= k.start && offset < k.end);
  if (!t) return null;
  const { start, end, ...tok } = t;
  return tok;
}

// A path is anchored (/, ~/, ./, ../), ends in a slash or in a known name or extension; a slash
// inside alone is not enough ("and/or", 10/07/2026), nor a number or a version.
function looksLikePath(w) {
  if (!w || w.length > 1024 || w.includes("://")) return false;
  const folder = w.endsWith("/");                    // "docs/specs/": a folder's name, as "ls -F" prints one
  const name = w.replace(/\/+$/, "").split("/").pop();
  if (!name || /^[\d.:,-]+$/.test(name)) return false;
  if (folder || /^(\/|~\/|\.\.?\/)/.test(w)) return true;
  if (NAMED.has(name)) return true;
  const dot = name.lastIndexOf(".");
  return dot > 0 && EXTENSIONS.has(name.slice(dot + 1).toLowerCase());
}

/** What an OSC 8 hyperlink's address opens (AC-35), or null: an http or https address as one, a
 *  file:// one with no host or "localhost" as its absolute path; any other scheme is no link. */
export function hrefToken(href) {
  let u;
  try { u = new URL(href); } catch { return null; }
  if (u.protocol === "http:" || u.protocol === "https:") return { kind: "url", value: u.href };
  if (u.protocol !== "file:" || (u.hostname && u.hostname !== "localhost")) return null;
  try { return { kind: "path", value: decodeURIComponent(u.pathname) }; } catch { return null; }
}

/** The absolute path a printed path names, from the pane's folder and home; null when it cannot. */
export function absolutePath(value, cwd, home) {
  let p;
  if (value.startsWith("/")) p = value;
  else if (value === "~" || value.startsWith("~/")) {
    if (!home) return null;
    p = home + value.slice(1);
  } else {
    if (!cwd) return null;
    p = `${cwd}/${value}`;
  }
  const out = [];
  for (const part of p.split("/")) {
    if (!part || part === ".") continue;
    if (part === "..") out.pop();
    else out.push(part);
  }
  return "/" + out.join("/");
}
