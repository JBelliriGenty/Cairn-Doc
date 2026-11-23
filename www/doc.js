// cairn-doc page. A doc is HTML made by the server from Markdown, with the raw HTML
// of the doc escaped: it is set as it is. Everything else is set with textContent.
"use strict";

const $ = s => document.querySelector(s);

function el(tag, props, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (k === "class") e.className = v;
    else if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k in e) e[k] = v;
    else e.setAttribute(k, v);
  }
  for (const k of kids.flat(3)) if (k != null && k !== false && k !== "") e.append(k);
  return e;
}

let meta = null;    // answer of /api/docs: who is signed in, the repositories and their docs
let wanted = "";    // words of the search a doc was opened from: shown in that doc
const view = $("#view");
const plural = (n, one, many) => n + " " + (n > 1 ? many : one);

async function api(path) {
  const r = await fetch(path, { redirect: "manual" });
  // Sign-in lost (session ended at the proxy): the proxy answers with a redirect
  // to its sign-in page, which a background request cannot follow. Reload once.
  if (r.type === "opaqueredirect" || r.status === 401) {
    let last = 0;
    try { last = Number(sessionStorage.getItem("cairn-doc-reload")) || 0; } catch (e) { /* storage blocked */ }
    if (Date.now() - last > 15000) {
      try { sessionStorage.setItem("cairn-doc-reload", String(Date.now())); } catch (e) { /* storage blocked */ }
      location.reload();
      await new Promise(() => {});
    }
    throw new Error("la session est finie, recharge la page");
  }
  const j = await r.json().catch(() => ({ error: "request failed" }));
  if (!r.ok) throw new Error(j.error || "request failed");
  return j;
}

// Mermaid is a large file (about 3 MB): fetched once, by the first doc that has a
// ```mermaid block. Same origin, pinned version (the name of the file says which).
let mermaidReady = null;
function loadMermaid() {
  mermaidReady ??= new Promise((resolve, reject) => {
    document.head.append(el("script", { src: "mermaid-11.12.0.min.js", onload: resolve,
      onerror: () => { mermaidReady = null; reject(new Error("mermaid.js not loaded")); } }));
  });
  return mermaidReady;
}

let diagrams = 0;
const darkScheme = matchMedia("(prefers-color-scheme: dark)");

// Draws the source into box as SVG. "strict": no HTML and no click in a diagram.
// Any failure leaves the source as text, plus a short message.
async function drawDiagram(box, source) {
  const id = "diagram-" + (++diagrams);
  try {
    await loadMermaid();
    mermaid.initialize({ startOnLoad: false, securityLevel: "strict", suppressErrorRendering: true, theme: darkScheme.matches ? "dark" : "default" });
    const { svg } = await mermaid.render(id, source);
    const shown = el("div", { class: "diagram" });
    shown.innerHTML = svg;   // SVG built and sanitised by Mermaid itself (strict)
    box.replaceChildren(shown);
  } catch (e) {
    document.getElementById("d" + id)?.remove();   // what this failed render can leave
    box.replaceChildren(el("p", { class: "meta" }, "Ce schéma n'a pas pu être dessiné. Voici sa source."), el("pre", {}, source));
  }
}
darkScheme.addEventListener("change", () => {
  document.querySelectorAll(".mermaid").forEach(box => drawDiagram(box, box.dataset.source));
});

function copyButton(text, shown) {
  const say = (b, word) => { b.textContent = word; setTimeout(() => { b.textContent = "Copier"; }, 1600); };
  return el("button", { type: "button", onclick: async ev => {
    try { await navigator.clipboard.writeText(text); say(ev.target, "Copié"); }
    catch (e) { getSelection().selectAllChildren(shown); say(ev.target, "Ctrl+C"); }   // clipboard refused: selected
  } }, "Copier");
}

const repoOf = name => meta.repos.find(r => r.name === name);
const docHref = (repo, path) => "#/d/" + repo + "/" + path.split("/").map(encodeURIComponent).join("/");
// Same rule as the forges for the anchor of a heading.
const slug = s => "h-" + s.toLowerCase().trim().replace(/[^\p{L}\p{N}\s_-]/gu, "").replace(/\s/g, "-");

// Path of a relative link, from the doc that holds it.
function resolve(base, rel) {
  const parts = rel.startsWith("/") ? [] : base.split("/").slice(0, -1);
  for (const p of rel.split("/")) {
    if (p === "..") parts.pop();
    else if (p && p !== ".") parts.push(p);
  }
  return parts.join("/");
}

// First doc that passes the test: in the repository of the doc, then in the others.
function findDoc(repo, test) {
  for (const r of [repoOf(repo), ...meta.repos.filter(r => r.name !== repo)]) {
    const f = r.files.find(f => test(f.path));
    if (f) return docHref(r.name, f.path);
  }
  return null;
}

// Plain mentions become links: "docs/21", "ADR 0083", "SHOP-51".
function linkMentions(root, repo) {
  const keys = meta.ticket_keys.map(k => k.replace(/[^A-Za-z0-9]/g, "")).filter(Boolean).join("|") || "(?!)";
  const mentions = new RegExp("\\bdocs/(\\d{2})(?:-[a-z0-9-]+)?(?:\\.md)?|\\bADR[ -]?(\\d{3,4})\\b|\\b((?:" + keys + ")-\\d+)\\b", "g");
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes = [];
  while (walker.nextNode()) nodes.push(walker.currentNode);
  for (const n of nodes) {
    if (n.parentElement?.closest("pre, a, h1")) continue;   // no parent element: blank text between two blocks
    const text = n.nodeValue, out = [];
    let last = 0;
    for (const m of text.matchAll(mentions)) {
      let href = null, ticket = false;
      if (m[1]) {
        href = findDoc(repo, p => p === m[0] || p === m[0] + ".md")
          || findDoc(repo, p => p.startsWith("docs/" + m[1] + "-") && !p.endsWith("-journal.md"));
      } else if (m[2]) {
        const adr = new RegExp("(^|/)adr/0*" + Number(m[2]) + "-");
        href = findDoc(repo, p => adr.test(p));
      } else if (meta.plan_url) {
        href = meta.plan_url + "/#/t/" + m[3];
        ticket = true;
      }
      if (!href) continue;
      out.push(text.slice(last, m.index), el("a", ticket ? { href, class: "ticket", target: "_blank", rel: "noopener noreferrer" } : { href, class: "ref" }, m[0]));
      last = m.index + m[0].length;
    }
    if (out.length) n.replaceWith(...out, text.slice(last));
  }
}

// A numbered procedure of 3 steps or more gets a cursor: one step at a time, or all (at rest).
let cursors = 0;
function stepCursor(ol) {
  const steps = [...ol.children], n = steps.length, id = "steps-" + (++cursors);
  const range = el("input", { type: "range", id, min: 1, max: n, value: n });
  const out = el("output", { for: id });
  const play = el("button", { type: "button" }, "▶ Jouer");
  let touched = false, timer = null;
  const show = () => {
    const v = +range.value;
    steps.forEach((li, i) => {
      li.classList.toggle("off", i + 1 > v);
      li.classList.toggle("current", touched && i + 1 === v);
    });
    out.textContent = v + " / " + n;
  };
  const stop = () => { clearInterval(timer); timer = null; play.textContent = "▶ Jouer"; };
  range.addEventListener("input", () => { touched = true; show(); });
  play.addEventListener("click", () => {
    if (timer) return stop();
    touched = true;
    if (+range.value >= n) range.value = 1;
    show();
    play.textContent = "❚❚ Pause";
    timer = setInterval(() => {
      if (+range.value >= n || !ol.isConnected) return stop();
      range.value = +range.value + 1;
      show();
    }, 1500);
  });
  ol.classList.add("steps");
  ol.before(el("div", { class: "control" }, el("label", { for: id }, "Étape"), range, out, play));
  show();
}

// What the page adds to the HTML of a doc. `root` is not in the page yet: nothing loads.
function enhance(root, repo, path) {
  for (const pre of root.querySelectorAll("pre")) {
    const code = pre.textContent.replace(/\n$/, "");
    const box = el("div", { class: "code" });
    pre.replaceWith(box);
    let shown = pre;
    if (pre.firstElementChild?.classList.contains("language-mermaid")) {
      shown = el("div", { class: "mermaid" }, el("pre", {}, code));   // the source, until the drawing is ready
      shown.dataset.source = code;
      drawDiagram(shown, code);
    }
    box.append(shown, copyButton(code, shown));
  }
  for (const t of root.querySelectorAll("table")) {
    const wrap = el("div", { class: "table" });
    t.replaceWith(wrap);
    wrap.append(t);
  }
  for (const h of root.querySelectorAll("h1, h2, h3, h4")) h.id = slug(h.textContent);
  const known = p => repoOf(repo).files.some(f => f.path === p);
  for (const a of root.querySelectorAll("a[href]")) {
    const href = a.getAttribute("href");
    if (/^https?:/i.test(href)) { a.target = "_blank"; a.rel = "noopener noreferrer"; continue; }
    if (/^mailto:/i.test(href)) continue;
    if (href.startsWith("#")) {   // a section of this doc: the address of the page keeps the doc
      a.addEventListener("click", ev => { ev.preventDefault(); document.getElementById("h-" + decodeURIComponent(href.slice(1)))?.scrollIntoView(); });
      continue;
    }
    let target = null;
    try { target = /^[a-z][a-z0-9+.-]*:/i.test(href) ? null : resolve(path, decodeURIComponent(href.split("#")[0])); } catch (e) { /* bad escape */ }
    if (target && known(target)) a.setAttribute("href", docHref(repo, target));
    else a.removeAttribute("href");   // not a doc of this repository: not served
  }
  for (const img of root.querySelectorAll("img[src]")) {
    const src = img.getAttribute("src");
    if (!/^[a-z][a-z0-9+.-]*:/i.test(src)) img.setAttribute("src", "raw?repo=" + encodeURIComponent(repo) + "&path=" + encodeURIComponent(resolve(path, src)));
  }
  linkMentions(root, repo);
  for (const b of root.querySelectorAll("blockquote, p")) {
    if (b.tagName === "P" && b.closest("blockquote, li, td")) continue;
    const m = /^(avertissement|attention|note)\s*:/i.exec(b.textContent.trim());
    if (m) b.classList.add("callout", m[1].toLowerCase());
  }
  for (const ol of root.querySelectorAll("ol")) {
    if (!ol.parentElement?.closest("li") && ol.children.length >= 3) stepCursor(ol);
  }
}

function steBox(s) {
  if (!s.sentences) return null;
  const pct = Math.round(100 * (s.sentences - s.long_sentences) / s.sentences);
  return el("details", { class: "ste" },
    el("summary", {}, el("span", { class: "chip " + (pct >= 80 ? "ok" : "wait") }, "STE " + pct + " %"),
      " " + plural(s.long_sentences, "phrase longue", "phrases longues") + " sur " + s.sentences
      + ", " + plural(s.long_paragraphs, "paragraphe long", "paragraphes longs") + " sur " + s.paragraphs),
    el("p", {}, "Une phrase est longue au-delà de " + s.max_words + " mots. Un paragraphe est long au-delà de "
      + s.max_sentences + " phrases. Les titres, les tableaux et le code ne comptent pas."),
    s.examples.length ? el("ol", {}, s.examples.map(x => el("li", {}, x))) : null);
}

// Shows the first place where the words of the search are, in the doc just opened.
function reveal(root, q) {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const n = walker.currentNode, at = n.nodeValue.toLowerCase().indexOf(q.toLowerCase());
    if (at < 0) continue;
    const range = document.createRange();
    range.setStart(n, at);
    range.setEnd(n, at + q.length);
    const mark = el("mark");
    range.surroundContents(mark);
    mark.scrollIntoView({ block: "center" });
    return;
  }
  scrollTo(0, 0);
}

async function showDoc(repo, path) {
  const d = await api("api/doc?repo=" + encodeURIComponent(repo) + "&path=" + encodeURIComponent(path));
  const tpl = document.createElement("template");
  tpl.innerHTML = d.html;   // made by the server: the raw HTML of the doc is escaped there
  enhance(tpl.content, repo, path);
  const heads = [...tpl.content.querySelectorAll("h2")];
  const toc = heads.length > 2 && el("details", { class: "toc" }, el("summary", {}, "Sommaire"),
    el("ul", {}, heads.map(h => el("li", {}, el("a", { href: "#", onclick: ev => { ev.preventDefault(); h.scrollIntoView({ behavior: "smooth" }); } }, h.textContent)))));
  const art = el("article", {}, tpl.content);
  document.title = d.title + " · Cairn Doc";
  // An archive says so first, with the way to the doc up to date when there is one.
  let banner = "";
  if (d.archived) {
    const now = path.replace(/-journal\.md$/, ".md");
    const live = now !== path && repoOf(repo).files.find(f => f.path === now && !f.archived);
    banner = el("p", { class: "callout note" }, "Archive : cette doc est gardée pour l'histoire. Elle n'est plus à jour.",
      live ? [" État actuel : ", el("a", { href: docHref(repo, now) }, live.title), "."] : "");
  }
  view.replaceChildren(el("p", { class: "eyebrow" }, repoOf(repo).title + " · " + path), banner, steBox(d.ste) || "", toc || "", art);
  if (wanted) reveal(art, wanted);
  else scrollTo(0, 0);
  wanted = "";
}

// The words found, marked in a line of a doc.
function marked(text, q) {
  const out = [], low = text.toLowerCase();
  let i = 0, at;
  while ((at = low.indexOf(q, i)) >= 0) {
    out.push(text.slice(i, at), el("mark", {}, text.slice(at, at + q.length)));
    i = at + q.length;
  }
  return [...out, text.slice(i)];
}

async function showSearch(typed) {
  const q = typed.trim().toLowerCase();
  $("#q").value = typed;
  const r = await api("api/search?q=" + encodeURIComponent(q));
  const result = q.length < 2 ? "Écris au moins 2 lettres."
    : !r.total && r.more ? "Trop de passages. Précise la recherche."
    : !r.total ? "Aucun passage trouvé."
    : plural(r.total, "passage", "passages") + " dans " + plural(r.docs.length, "doc", "docs") + "." + (r.more ? " Il y en a d'autres : précise la recherche." : "");
  document.title = "Recherche · Cairn Doc";
  view.replaceChildren(el("h1", {}, "Recherche : " + typed), el("p", { class: "meta" }, result),
    ...r.docs.map(d => el("section", { class: "hit" },
      el("span", {}, el("a", { class: "hit-title", href: docHref(d.repo, d.path), onclick: () => { wanted = q; } }, d.title), d.archived && [" ", archiveChip()]),
      el("span", { class: "meta" }, repoOf(d.repo).title + " · " + d.path),
      el("ul", {}, d.hits.slice(0, 4).map(h => el("li", {}, marked(h.text, q))),
        d.hits.length > 4 && el("li", { class: "meta" }, "et " + plural(d.hits.length - 4, "autre passage", "autres passages"))))));
  scrollTo(0, 0);
}

function showHome() {
  document.title = "Cairn Doc";
  view.replaceChildren(el("h1", {}, "Docs"),
    el("p", { class: "lead" }, "Choisis une doc dans le menu. Ou cherche un mot dans toutes les docs."),
    el("div", { class: "table" }, el("table", {},
      el("tr", {}, el("th", {}, "Dépôt"), el("th", {}, "Docs à jour"), el("th", {}, "Archives")),
      meta.repos.map(r => el("tr", {}, el("td", {}, r.title), el("td", { class: "num" }, String(current(r).length)),
        el("td", { class: "num" }, String(archives(r).length)))))),
    el("p", { class: "meta" }, "Une archive est un journal daté, ou une doc dont le titre dit « archivé », « arrêté le », « démonté » ou « abandonné ». Elle reste lisible. La recherche la montre après les docs à jour."));
}

const current = r => r.files.filter(f => !f.archived);
const archives = r => r.files.filter(f => f.archived);
const archiveChip = () => el("span", { class: "chip arch" }, "Archive");

// The menu: one block per repository, one per folder, the archives last in their own
// closed block. The block of the doc on screen is open.
function nav(repo, path) {
  const link = (r, f) => el("a", { href: docHref(r.name, f.path), ...(r.name === repo && f.path === path ? { "aria-current": "page" } : {}) }, f.title);
  $("#nav").replaceChildren(...meta.repos.map(r => {
    const dirs = new Map(), old = archives(r);
    for (const f of current(r)) {
      const d = f.path.includes("/") ? f.path.slice(0, f.path.lastIndexOf("/")) : "";
      if (!dirs.has(d)) dirs.set(d, []);
      dirs.get(d).push(f);
    }
    const here = list => r.name === repo && list.some(f => f.path === path);
    // A folder is open when it holds the doc on screen; "docs" is open in the repository on screen.
    const block = ([d, list]) => d
      ? el("details", { class: "dir", open: here(list) || (r.name === repo && d === "docs") }, el("summary", {}, d), list.map(f => link(r, f)))
      : list.map(f => link(r, f));
    // the docs near the root first; the folders 3 levels deep or more (README of a
    // tool inside ansible/roles/...) go to their own closed block
    const sorted = [...dirs].sort(([a], [b]) => a.split("/").length - b.split("/").length || a.localeCompare(b));
    const code = sorted.filter(([d]) => d.split("/").length >= 3);
    return el("details", { open: r.name === repo }, el("summary", {}, r.title, el("small", {}, " " + current(r).length)),
      sorted.filter(([d]) => d.split("/").length < 3).map(block),
      code.length && el("details", { class: "dir others", open: code.some(([, list]) => here(list)) },
        el("summary", {}, "Dossiers du code (" + code.reduce((n, [, list]) => n + list.length, 0) + ")"), code.map(block)),
      old.length && el("details", { class: "dir archives", open: r.name === repo && old.some(f => f.path === path) },
        el("summary", {}, "Archives (" + old.length + ")"), old.map(f => link(r, f))));
  }));
}

async function route() {
  const hash = location.hash;
  document.body.classList.remove("navopen");
  try {
    if (hash.startsWith("#/d/")) {
      const rest = hash.slice(4), cut = rest.indexOf("/");
      const repo = rest.slice(0, cut), path = decodeURIComponent(rest.slice(cut + 1));
      if (!repoOf(repo)) throw new Error("no such doc");
      nav(repo, path);
      await showDoc(repo, path);
    } else if (hash.startsWith("#/q/")) {
      nav();
      await showSearch(decodeURIComponent(hash.slice(4)));
    } else {
      nav();
      showHome();
    }
  } catch (e) {
    view.replaceChildren(el("p", { class: "callout avertissement" }, e.message === "no such doc" ? "Cette doc n'existe pas." : "La demande a échoué : " + e.message));
  }
}

addEventListener("hashchange", route);
$("#search").addEventListener("submit", ev => {
  ev.preventDefault();
  const q = $("#q").value.trim();
  if (q) location.hash = "#/q/" + encodeURIComponent(q);
});
$("#menu").addEventListener("click", () => document.body.classList.toggle("navopen"));
(async () => {
  try {
    meta = await api("api/docs");
    $("#who").textContent = meta.user;
    $("#version").textContent = "Cairn Doc " + meta.version;
    await route();
  } catch (e) {
    view.replaceChildren(el("p", { class: "callout avertissement" }, "La demande a échoué : " + e.message));
  }
})();
