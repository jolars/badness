import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { createDocument } from "@mixmark-io/domino";
import {
  chapters,
  distRoot,
  docsRoot,
  origin,
  pageUrl,
  projectRoot,
} from "./content.mjs";
import { redirects } from "./routes.mjs";

function htmlFiles(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    return entry.isDirectory()
      ? htmlFiles(path)
      : path.endsWith(".html")
        ? [path]
        : [];
  });
}
const routes = JSON.parse(
  readFileSync(join(distRoot, "markdown-routes.json"), "utf8"),
);
const aliases = { ...routes.redirects, ...redirects };
const pages = new Map(
  htmlFiles(distRoot).map((path) => [
    path,
    createDocument(readFileSync(path, "utf8")),
  ]),
);
const errors = [];
function fileFor(path) {
  for (const candidate of [
    path,
    `${path}.html`,
    `${path.replace(/\/$/, "")}/index.html`,
  ]) {
    const file = join(distRoot, candidate);
    if (existsSync(file) && statSync(file).isFile()) return file;
  }
}
function targetFor(url) {
  for (let count = 0; count < 5 && aliases[url.pathname]; count++) {
    const destination = new URL(aliases[url.pathname], origin);
    if (!destination.hash) destination.hash = url.hash;
    url = destination;
  }
  return { url, file: fileFor(decodeURIComponent(url.pathname)) };
}
for (const [path, document] of pages) {
  const rel = relative(distRoot, path).replaceAll("\\", "/");
  const canonical = rel.endsWith("index.html")
    ? "/" + rel.slice(0, -10)
    : "/" + rel.replace(/\.html$/, "");
  if (rel !== "404.html") {
    assert.equal(
      document.querySelector("link[rel=canonical]")?.getAttribute("href"),
      origin + canonical,
      `canonical URL for ${rel}`,
    );
    assert.equal(
      document
        .querySelector("meta[property='og:url']")
        ?.getAttribute("content"),
      origin + canonical,
    );
    assert.ok(
      document
        .querySelector("meta[property='og:image']")
        ?.getAttribute("content"),
    );
    assert.equal(
      document
        .querySelector("meta[name='twitter:card']")
        ?.getAttribute("content"),
      "summary_large_image",
    );
  }
  assert.doesNotMatch(
    document.documentElement.outerHTML,
    /\{\{\s*(?:badness-version|changelog|[\w-]*benchmark[\w-]*)\s*\}\}/,
    rel,
  );
  for (const element of Array.from(
    document.querySelectorAll("[href], [src]"),
  )) {
    const value = element.getAttribute("href") ?? element.getAttribute("src");
    if (!value) continue;
    const url = new URL(value, origin + canonical);
    if (url.origin !== origin) continue;
    const target = targetFor(url);
    if (!target.file) errors.push(`${rel}: missing ${value}`);
    else if (
      target.url.hash &&
      pages.has(target.file) &&
      !pages
        .get(target.file)
        .getElementById(decodeURIComponent(target.url.hash.slice(1)))
    )
      errors.push(`${rel}: missing anchor ${value}`);
  }
}
const legacy = JSON.parse(
  readFileSync(join(docsRoot, "tests/legacy-anchors.json"), "utf8"),
);
for (const [path, ids] of Object.entries(legacy)) {
  const document = pages.get(targetFor(new URL(pageUrl(path), origin)).file);
  for (const id of ids)
    if (!document?.getElementById(id))
      errors.push(`${path}: missing legacy anchor #${id}`);
}
for (const [from, to] of Object.entries(aliases)) {
  const target = targetFor(new URL(from, origin));
  if (!target.file || aliases[target.url.pathname])
    errors.push(`Invalid redirect: ${from} -> ${to}`);
  if (
    target.url.hash &&
    target.file &&
    pages.has(target.file) &&
    !pages.get(target.file).getElementById(target.url.hash.slice(1))
  )
    errors.push(`Invalid redirect fragment: ${from} -> ${to}`);
}
for (const [source, target] of [
  ["scripts/badness-installer.sh", "install"],
  ["scripts/badness-installer.ps1", "install.ps1"],
  ["badness.schema.json", "badness.schema.json"],
  ["branding/og.png", "images/og.png"],
])
  assert.deepEqual(
    readFileSync(join(distRoot, target)),
    readFileSync(join(projectRoot, source)),
  );
assert.ok(existsSync(join(distRoot, "playground/pkg/badness_wasm_bg.wasm")));
const sitemap = readFileSync(join(distRoot, "sitemap.xml"), "utf8");
for (const path of chapters()) {
  assert.ok(
    sitemap.includes(`<loc>${origin + pageUrl(path)}</loc>`),
    `sitemap entry for ${path}`,
  );
  assert.ok(existsSync(join(distRoot, "agent-markdown", path)));
}
assert.doesNotMatch(sitemap, /404\.html|\.html<\/loc>|agent-markdown/);
assert.equal(errors.length, 0, errors.join("\n"));
console.log(
  `Checked ${pages.size} HTML pages, ${Object.keys(aliases).length} redirects, legacy anchors, Markdown, and downloads.`,
);
