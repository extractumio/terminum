// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// The one Markdown configuration: raw HTML is disabled (a README must not run script), only
// safe link schemes survive, remote images are not loaded. No token here: the web app's output
// widgets (AC-56) render with it outside the panel, and say how images are shown.

import MarkdownIt from "markdown-it";
import taskLists from "markdown-it-task-lists";
import footnote from "markdown-it-footnote";
import { decodePath, hasScheme, resolvePath } from "./paths";
import { saidLabels } from "./said";

/** env: the folder relative links and images resolve against, and the URL of a local image
 *  ("" when it is not loaded: its alt text shows instead). */
/** imagePath(path): the path a local image is filled from (api.ts hydrateRaw), "" for none. */
/** said: a task's comment, its label lines set apart (said.ts). */
export type MdEnv = { dir: string; imagePath: (path: string) => string; said?: boolean; labelText?: (source: string) => string };

function markdown(options: { typographer?: boolean; breaks?: boolean }) {
  const md = new MarkdownIt({ html: false, linkify: true, ...options })
    .use(taskLists, { enabled: false, label: true })
    .use(footnote)
    .use(saidLabels);

  // Only these link schemes survive; everything else (javascript:, file:, data: for links) is dropped.
  md.validateLink = (url) => /^(https?:|mailto:|#|\.{0,2}\/|[^:]*$)/i.test(url.trim());

  md.renderer.rules.image = (tokens, idx, _opts, e) => {
    const env = e as MdEnv;
    const t = tokens[idx];
    const src = String(t.attrGet("src") ?? "");
    const file = hasScheme(src) || src.startsWith("data:") ? "" : env.imagePath(resolvePath(env.dir, decodePath(src.split(/[?#]/)[0])));
    const alt = md.utils.escapeHtml(t.content);
    // remote images are not loaded (CSP img-src 'self'); show the alt text as a link instead; a
    // local one is fetched with the sign-in and shown from a blob: (api.ts hydrateRaw)
    return file
      ? `<img data-raw="${md.utils.escapeHtml(file)}" alt="${alt}">`
      : `<a href="${md.utils.escapeHtml(src)}" class="remote-img">🖼 ${alt || md.utils.escapeHtml(src)}</a>`;
  };

  // heading anchors, so "#section" links work inside the document
  md.renderer.rules.heading_open = (tokens, idx, opts, env, self) => {
    const inline = tokens[idx + 1];
    const heading = inline?.content ?? "";
    const slug = ((env as MdEnv | undefined)?.labelText?.(heading) ?? heading).toLowerCase().trim().replace(/[^\p{L}\p{N}\s-]/gu, "").replace(/\s/g, "-"); // GitHub-compatible slugs
    if (slug) tokens[idx].attrSet("id", slug);
    return self.renderToken(tokens, idx, opts);
  };
  return md;
}

const md = markdown({ typographer: true });
// Terminal prose keeps its logical line feeds and literal paths such as "weekly--report.html".
let terminal: ReturnType<typeof markdown>;
export const terminalMarkdownHtml = (text: string, labelText?: MdEnv["labelText"]): string => (terminal ??= markdown({ breaks: true })).render(text, { dir: "/", imagePath: () => "", labelText });

export const renderMd = (text: string, env: MdEnv): string => md.render(text, env);

/** The path a task's or report's local picture is read from: its own file's, else none (an `imagePath`). */
export const ownFile = (path: string) => (path.startsWith("/api/task-files/") ? path : "");
