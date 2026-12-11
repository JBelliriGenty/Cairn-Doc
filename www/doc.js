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
// Language of the docs: French by default (the reference), the choice kept in this
// browser. `forced`: the language of the file a search result points to, once.
const LANG_KEY = "cairn-doc-lang";
let lang = "fr", forced = "";
try { lang = localStorage.getItem(LANG_KEY) || "fr"; } catch (e) { /* storage blocked */ }
const LANG_NAME = { fr: "française", en: "anglaise" };
const view = $("#view");
const plural = (n, one, many) => n + " " + (n > 1 ? many : one);

// The version of the server that sent this script (the first answer), and
// whether it has been deployed since: the next move reloads the page.
let BUILT = null, OUTDATED = false;
async function api(path) {
  const r = await fetch(path, { redirect: "manual" });
  const v = r.headers.get("X-Doc-Version");
  if (v) { BUILT = BUILT || v; if (v !== BUILT) OUTDATED = true; }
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
  document.querySelectorAll(".mermaid").forEach(box => drawDiagram(box, box.dataset.source).then(() => box.onDrawn?.()));
});

function copyButton(text, shown) {
  const say = (b, word) => { b.textContent = word; setTimeout(() => { b.textContent = "Copier"; }, 1600); };
  return el("button", { type: "button", onclick: async ev => {
    try { await navigator.clipboard.writeText(text); say(ev.target, "Copié"); }
    catch (e) { getSelection().selectAllChildren(shown); say(ev.target, "Ctrl+C"); }   // clipboard refused: selected
  } }, "Copier");
}

// The link to share, and its button: the link stays visible (selected if the clipboard is refused).
function copyLink(url) {
  const shown = el("code", {}, url);
  return el("p", { class: "copy-link" }, el("b", {}, "Lien : "), shown, " ", copyButton(url, shown));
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

// Plain mentions become links: "docs/21", "ADR 0083", "SHOP-51", "#/c/repo/folder"
// (also after the address of this site).
function linkMentions(root, repo) {
  const keys = meta.ticket_keys.map(k => k.replace(/[^A-Za-z0-9]/g, "")).filter(Boolean).join("|") || "(?!)";
  const site = "(?:\\b(?:https?://)?" + location.host.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "/)?";
  const mentions = new RegExp("\\bdocs/(\\d{2})(?:-[a-z0-9-]+)?(?:\\.md)?|\\bADR[ -]?(\\d{3,4})\\b|\\b((?:" + keys + ")-\\d+)\\b|"
    + site + "#/c/([\\w-]+(?:/[\\w.-]*[\\w-])*)", "g");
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
      } else if (m[4]) {
        if (repoOf(m[4].split("/")[0])) href = "#/c/" + m[4];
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
    if (href.startsWith("#/c/")) continue;   // a folder of a code map: the router opens it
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

// What a ticket says when it is about this doc: "docs/36" for a numbered doc,
// "ADR 0083" for a decision, else the path of the file. null: nothing precise enough.
function ticketQuery(path) {
  let m = /^docs\/(\d{2})-/.exec(path);
  if (m) return "docs/" + m[1];
  m = /(^|\/)adr\/(\d{3,4})-/.exec(path);
  if (m) return "ADR " + m[2];
  return path.includes("/") ? path : null;
}

const STATE_FR = { backlog: "Proposé", todo: "À faire", in_progress: "En cours", waiting: "En attente", done: "Fait", cancelled: "Annulé" };

// The tickets of Cairn Plan that name this doc, read by the browser with the session
// of the person: Cairn Plan shows only the projects that person sees. Any failure
// (no session, Cairn Plan down) leaves the box empty: the doc itself is enough.
async function linkedTickets(box, repo, path) {
  const q = ticketQuery(path);
  if (!meta.plan_url || !q) return;
  let found;
  try {
    const r = await fetch(meta.plan_url + "/api/search?q=" + encodeURIComponent(q) + "&project=" + encodeURIComponent(repoOf(repo).project || ""),
      { credentials: "include", redirect: "manual" });
    if (!r.ok) return;
    found = await r.json();
  } catch (e) { return; }
  if (!Array.isArray(found) || !found.length || !box.isConnected) return;
  const open = t => t.state !== "done" && t.state !== "cancelled";
  const list = [...found.filter(open), ...found.filter(t => !open(t))];
  const n = found.filter(open).length;
  box.replaceChildren(el("details", { class: "tickets", open: n > 0 && n <= 5 },
    el("summary", {}, plural(found.length, "ticket lié", "tickets liés") + (n ? " · " + n + " en cours" : ""),
      el("span", { class: "meta" }, " (citent « " + q + " »)")),
    el("ul", {}, list.map(t => el("li", { class: open(t) ? "" : "closed" },
      el("span", { class: "chip state-" + t.state }, STATE_FR[t.state] || t.state), " ",
      el("a", { class: "ticket", href: meta.plan_url + "/#/t/" + encodeURIComponent(t.id), target: "_blank", rel: "noopener noreferrer" }, t.id),
      " " + t.title,
      t.excerpt ? el("span", { class: "meta excerpt" }, t.excerpt) : null)))));
}

// FR | EN buttons. langs: {fr: "hand" | "auto", en: …}; a missing one is disabled,
// a translation by machine says so on its button. The choice is kept, then shown.
function langButtons(label, shown, langs, show) {
  return el("div", { class: "langs", role: "group", "aria-label": label }, ["fr", "en"].map(l =>
    el("button", { type: "button", "aria-pressed": String(shown === l), disabled: !langs[l],
      title: langs[l] === "auto" ? "Traduction automatique" : "",
      onclick: () => {
        lang = l;
        try { localStorage.setItem(LANG_KEY, l); } catch (e) { /* storage blocked */ }
        show().catch(e => view.replaceChildren(el("p", { class: "callout avertissement" }, "La demande a échoué : " + e.message)));
      } }, l.toUpperCase() + (langs[l] === "auto" ? " (auto)" : ""))));
}

// FR | EN of a doc, when it has both.
function langSwitch(d, repo, path) {
  if (Object.keys(d.langs).length < 2) return "";
  return langButtons("Langue de la doc", d.lang, d.langs, () => showDoc(repo, path));
}

async function showDoc(repo, path) {
  const want = forced || lang;
  forced = "";
  const d = await api("api/doc?repo=" + encodeURIComponent(repo) + "&path=" + encodeURIComponent(path) + "&lang=" + encodeURIComponent(want));
  const tpl = document.createElement("template");
  tpl.innerHTML = d.html;   // made by the server: the raw HTML of the doc is escaped there
  enhance(tpl.content, repo, d.path);   // the file shown: its links and images are relative to it
  const heads = [...tpl.content.querySelectorAll("h2")];
  const toc = heads.length > 2 && el("details", { class: "toc" }, el("summary", {}, "Sommaire"),
    el("ul", {}, heads.map(h => el("li", {}, el("a", { href: "#", onclick: ev => { ev.preventDefault(); h.scrollIntoView({ behavior: "smooth" }); } }, h.textContent)))));
  const art = el("article", d.lang ? { lang: d.lang } : {}, tpl.content);
  document.title = d.title + " · Cairn Doc";
  // An archive says so first, with the way to the doc up to date when there is one.
  let banner = "";
  if (d.archived) {
    const now = path.replace(/-journal\.md$/, ".md");
    const live = now !== path && repoOf(repo).files.find(f => f.path === now && !f.archived);
    banner = el("p", { class: "callout note" }, "Archive : cette doc est gardée pour l'histoire. Elle n'est plus à jour.",
      live ? [" État actuel : ", el("a", { href: docHref(repo, now) }, live.title), "."] : "");
  }
  const source = Object.keys(d.langs).find(l => d.langs[l] === "hand");
  const langNote = d.auto ? el("p", { class: "callout note" }, "Traduction automatique (Claude Haiku) de la version " + LANG_NAME[source] + ". La version " + LANG_NAME[source] + " fait foi.")
    : d.missing && LANG_NAME[want] ? el("p", { class: "callout note" }, "Pas de version " + LANG_NAME[want] + " : la doc s'affiche dans sa langue d'origine.")
    : "";
  const tickets = el("div", { class: "tickets-box" });
  view.replaceChildren(el("div", { class: "doc-head" }, el("p", { class: "eyebrow" }, repoOf(repo).title + " · " + d.path), langSwitch(d, repo, path)),
    langNote, banner, steBox(d.ste) || "", tickets, toc || "", art);
  linkedTickets(tickets, repo, path);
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
      el("span", {}, el("a", { class: "hit-title", href: docHref(d.repo, d.path), onclick: () => { wanted = q; forced = d.lang || ""; } }, d.title),
        d.lang && [" ", el("span", { class: "chip lang" }, d.lang.toUpperCase() + (d.auto ? " (auto)" : ""))], d.archived && [" ", archiveChip()]),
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
      el("tr", {}, el("th", {}, "Dépôt"), el("th", {}, "Docs à jour"), el("th", {}, "Archives"), el("th", {}, "Code")),
      meta.repos.map(r => el("tr", {}, el("td", {}, r.title), el("td", { class: "num" }, String(current(r).length)),
        el("td", { class: "num" }, String(archives(r).length)), el("td", {}, el("a", { href: "#/c/" + r.name }, "Comprendre")))))),
    el("p", { class: "meta" }, "Une archive est un journal daté, ou une doc dont le titre dit « archivé », « arrêté le », « démonté » ou « abandonné ». Elle reste lisible. La recherche la montre après les docs à jour."));
}

// "Comprendre le code": the files of code grouped by folder, at the depth chosen with
// the cursor. Built by the server from the clone at each visit: it follows the code.
const MAP_NODES = 18;   // more boxes make a diagram nobody can read
const fmt = n => n.toLocaleString("fr-FR");
const moduleOf = (path, depth) => {
  const parts = path.split("/").slice(0, -1);
  return parts.length ? parts.slice(0, depth).join("/") : "(racine)";
};

function groupMap(files, depth) {
  const mods = new Map();
  const get = k => mods.get(k) || mods.set(k, { name: k, files: [], lines: 0, uses: new Map(), usedBy: new Map() }).get(k);
  for (const f of files) {
    const m = get(moduleOf(f.path, depth));
    m.files.push(f);
    m.lines += f.lines;
  }
  for (const f of files) {
    const a = moduleOf(f.path, depth);
    for (const d of f.deps) {
      const b = moduleOf(files[d].path, depth);
      if (a === b) continue;
      get(a).uses.set(b, (get(a).uses.get(b) || 0) + 1);
      get(b).usedBy.set(a, (get(b).usedBy.get(a) || 0) + 1);
    }
  }
  return [...mods.values()].sort((x, y) => y.lines - x.lines);
}

// The largest modules that have a link: a box without arrows says nothing in a diagram.
const linked = mods => mods.filter(m => m.uses.size || m.usedBy.size).slice(0, MAP_NODES);

// Mermaid source of these modules and the links between them.
function mapDiagram(shown) {
  const id = new Map(shown.map((m, i) => [m.name, "m" + i]));
  const label = s => s.replace(/[^\p{L}\p{N} ._\/()-]/gu, "_");
  const lines = ["flowchart LR"];
  shown.forEach(m => lines.push("  " + id.get(m.name) + "[\"" + label(m.name) + " · " + fmt(m.lines) + " l.\"]"));
  for (const m of shown) for (const [to, n] of m.uses) if (id.has(to)) lines.push("  " + id.get(m.name) + " -->|" + n + "| " + id.get(to));
  return lines.join("\n");
}

function moduleBlock(m, repo, total, about, onFile) {
  const docs = repoOf(repo).files.filter(f => !f.archived && (m.name === "(racine)" ? !f.path.includes("/") : f.path.startsWith(m.name + "/")));
  const pairs = map => [...map].sort((a, b) => b[1] - a[1]).map(([k, n]) => k + " (" + n + ")").join(", ") || "aucun";
  const biggest = [...m.files].sort((a, b) => b.lines - a.lines);
  // a file: a click shows its code in the middle of the page
  const item = f => el("li", {}, el("button", { type: "button", class: "file", title: "Lire " + f.path, onclick: () => onFile(f.path) },
    f.path.slice(m.name === "(racine)" ? 0 : m.name.length + 1)), " · " + fmt(f.lines));
  const block = el("details", { class: "module" },
    el("summary", {}, el("b", {}, m.name), el("span", { class: "meta num" }, " " + plural(m.files.length, "fichier", "fichiers") + " · " + fmt(m.lines) + " lignes"),
      about ? el("span", { class: "about" }, about) : null,
      el("span", { class: "bar" }, el("span", { style: "width:" + Math.max(1, Math.round(100 * m.lines / total)) + "%" }))),
    el("p", {}, el("b", {}, "Utilise : "), pairs(m.uses)),
    el("p", {}, el("b", {}, "Utilisé par : "), pairs(m.usedBy)),
    copyLink(location.origin + location.pathname + mapHref(repo, m.name)),
    docs.length ? el("p", {}, el("b", {}, "Docs : "), docs.slice(0, 6).map((f, i) => [i ? ", " : "", el("a", { href: docHref(repo, f.path) }, f.title)])) : null,
    el("ul", { class: "mono" }, biggest.slice(0, 12).map(item)),
    biggest.length > 12 && el("details", { class: "more" }, el("summary", { class: "meta" }, "et " + plural(biggest.length - 12, "autre fichier", "autres fichiers")),
      el("ul", { class: "mono" }, biggest.slice(12).map(item))));
  block.dataset.module = m.name;
  return block;
}

// Zoom and move inside the diagram: wheel = zoom at the pointer, drag = move,
// buttons + − and "Ajuster" (the whole diagram in the frame). Returns the
// functions the page needs: fit() after a drawing, center(node) for a folder.
let mapObserver = null;   // ResizeObserver of the map on screen, dropped when the page changes
function panZoom(canvas, stage) {
  let x = 0, y = 0, k = 1, drag = null;
  const apply = () => { stage.style.transform = "translate(" + x + "px," + y + "px) scale(" + k + ")"; };
  const zoomAt = (f, mx, my) => {
    const k2 = Math.min(4, Math.max(0.1, k * f));
    x = mx - (mx - x) * k2 / k;
    y = my - (my - y) * k2 / k;
    k = k2;
    apply();
  };
  // readable: never smaller than 75 % (labels stay legible); the rest is reached by
  // moving. "Ajuster" and a double click show the whole diagram, however small.
  const fit = readable => {
    const svg = stage.querySelector("svg");
    if (!svg || !canvas.isConnected || !canvas.clientWidth || !canvas.clientHeight) return;
    const w = svg.viewBox.baseVal.width || svg.getBBox().width, h = svg.viewBox.baseVal.height || svg.getBBox().height;
    svg.setAttribute("width", w);
    svg.setAttribute("height", h);
    svg.style.maxWidth = "none";
    const cw = canvas.clientWidth, ch = canvas.clientHeight;
    k = Math.min(4, Math.max(readable === true ? 0.75 : 0.1, 0.94 * Math.min(cw / w, ch / h)));
    x = (cw - w * k) / 2;
    y = (ch - h * k) / 2;
    apply();
  };
  const center = node => {
    // place of the box in the stage before its transform: right even while a move is animated
    const s = stage.getBoundingClientRect(), n = node.getBoundingClientRect();
    if (!s.width) return;
    const f = stage.offsetWidth / s.width;
    x = canvas.clientWidth / 2 - (n.left - s.left + n.width / 2) * f * k;
    y = canvas.clientHeight / 2 - (n.top - s.top + n.height / 2) * f * k;
    stage.classList.add("moving");
    apply();
    setTimeout(() => stage.classList.remove("moving"), 300);
  };
  canvas.addEventListener("wheel", ev => {
    ev.preventDefault();
    const c = canvas.getBoundingClientRect();
    zoomAt(ev.deltaY < 0 ? 1.15 : 1 / 1.15, ev.clientX - c.left, ev.clientY - c.top);
  }, { passive: false });
  canvas.addEventListener("pointerdown", ev => {
    if (ev.button !== 0 || ev.target.closest("button")) return;
    drag = { px: ev.clientX, py: ev.clientY, x, y, moved: false, id: ev.pointerId };
  });
  canvas.addEventListener("pointermove", ev => {
    if (!drag) return;
    const dx = ev.clientX - drag.px, dy = ev.clientY - drag.py;
    // captured only once it is a drag: a plain click still reaches the box under the pointer
    if (!drag.moved && Math.abs(dx) + Math.abs(dy) > 4) { drag.moved = true; canvas.setPointerCapture(drag.id); }
    if (!drag.moved) return;
    x = drag.x + dx;
    y = drag.y + dy;
    apply();
  });
  // a drag that moved is not a click on the box under the pointer
  canvas.addEventListener("pointerup", () => { canvas.dataset.dragged = drag?.moved ? "1" : ""; drag = null; });
  const mid = () => [canvas.clientWidth / 2, canvas.clientHeight / 2];
  canvas.append(el("div", { class: "map-tools" },
    el("button", { type: "button", title: "Zoomer", "aria-label": "Zoomer", onclick: () => zoomAt(1.3, ...mid()) }, "+"),
    el("button", { type: "button", title: "Dézoomer", "aria-label": "Dézoomer", onclick: () => zoomAt(1 / 1.3, ...mid()) }, "−"),
    el("button", { type: "button", title: "Tout le schéma dans le cadre", onclick: () => fit() }, "Ajuster")));
  canvas.addEventListener("dblclick", () => fit());
  mapObserver?.disconnect();
  // the chosen box stays in the middle (the observer also fires once the map is on screen)
  mapObserver = new ResizeObserver(() => {
    fit(true);
    const chosen = stage.querySelector(".node.chosen");
    if (chosen) center(chosen);
  });
  mapObserver.observe(canvas);   // window resized, phone turned: the diagram follows
  return { fit, center };
}

// Colors of the code, as in an editor: comments, strings, numbers, key words, and
// type names (YAML keys, CSS properties, HTML tags). A few rules per family of
// languages, no parser. ponytail: a regex literal or a nested string can be colored
// wrongly; a real grammar (tree-sitter) if it matters.
const KW = {
  rs: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
  py: "and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield",
  js: "as async await break case catch class const continue default delete do else export extends false finally for from function if import in instanceof interface let new null of return static super switch this throw true try type typeof undefined var void while yield",
  go: "break case chan const continue default defer else fallthrough for func go goto if import interface map nil package range return select struct switch true false type var",
  sh: "case do done elif else esac export fi for function if in local return then until while",
  sql: "add alter and as by create delete drop exists from group having in index insert into is join key left not null on or order primary references select set table unique update values where with",
  tf: "data false locals module null output provider resource true variable for in if",
  yml: "true false null yes no",
};
const FAMILY = { ts: "js", tsx: "js", jsx: "js", mjs: "js", yaml: "yml", j2: "yml", toml: "yml" };
const tokenRules = new Map();
function tokenRule(ext) {
  if (tokenRules.has(ext)) return tokenRules.get(ext);
  const fam = FAMILY[ext] || ext;
  const c = [], str = [];
  if (["rs", "js", "go", "css", "tf"].includes(fam)) c.push("//[^\\n]*", "/\\*[\\s\\S]*?\\*/");
  if (["py", "sh", "yml", "tf"].includes(fam)) c.push("#[^\\n]*");
  if (ext === "j2") c.unshift("\\{#[\\s\\S]*?#\\}");
  if (fam === "sql") c.push("--[^\\n]*");
  if (fam === "html") c.push("<!--[\\s\\S]*?-->");
  if (fam === "py") str.push('"{3}[\\s\\S]*?"{3}', "'{3}[\\s\\S]*?'{3}");
  str.push('"(?:\\\\.|[^"\\\\\\n])*"');
  str.push(fam === "rs" ? "'(?:\\\\.|[^'\\\\\\n])'" : "'(?:\\\\.|[^'\\\\\\n])*'");   // Rust: 'a is a lifetime, not a string
  if (["js", "go"].includes(fam)) str.push("`(?:\\\\.|[^`\\\\])*`");
  const names = fam === "yml" ? "(?<=^[ \\t-]*)[\\w.-]+(?=:(?:\\s|$))"
    : fam === "css" ? "[\\w-]+(?=\\s*:[^:])"
    : fam === "html" ? "</?[\\w-]+"
    : fam === "sql" ? "(?!)"   // case-blind: a capital says nothing in SQL
    : "\\b[A-Z][A-Za-z0-9_]*\\b";
  // key words before type names: None, True, Self are key words
  const kw = KW[fam] ? "(?<k>\\b(?:" + KW[fam].split(" ").join("|") + ")\\b)|" : "";
  const rule = new RegExp((c.length ? "(?<c>" + c.join("|") + ")|" : "") + "(?<s>" + str.join("|") + ")|(?<n>\\b\\d[\\d_]*(?:\\.\\d+)?\\b)|" + kw + "(?<t>" + names + ")",
    "gmu" + (fam === "sql" ? "i" : ""));
  tokenRules.set(ext, rule);
  return rule;
}
// Text nodes and <span class="tk-x"> only: the code is never read as HTML.
function highlight(text, ext) {
  const out = document.createDocumentFragment();
  let last = 0;
  for (const m of text.matchAll(tokenRule(ext))) {
    if (!m[0]) continue;
    const kind = Object.keys(m.groups).find(g => m.groups[g] !== undefined);
    out.append(text.slice(last, m.index), el("span", { class: "tk-" + kind }, m[0]));
    last = m.index + m[0].length;
  }
  out.append(text.slice(last));
  return out;
}

const mapHref = (repo, name) => "#/c/" + repo + (name ? "/" + name.split("/").map(encodeURIComponent).join("/") : "");

// folder: "" (whole repository) or the folder of the address "#/c/<repo>/<folder>".
// file: the file of the address "#/c/<repo>/<folder>?f=<path>", shown at once.
async function showMap(repo, folder, file) {
  const { files, summaries = {} } = await api("api/map?repo=" + encodeURIComponent(repo) + "&lang=" + encodeURIComponent(lang));
  const r = repoOf(repo);
  document.title = "Comprendre " + r.title + " · Cairn Doc";
  document.body.classList.add("wide");
  const lines = files.reduce((n, f) => n + f.lines, 0), links = files.reduce((n, f) => n + f.deps.length, 0);
  // The folder of the address: depth 3 (the usual one) when the folder is a block there,
  // else its own depth (1 to 4); deeper than 4, its parent at depth 4.
  let wanted = folder ? folder.split("/").filter(Boolean).slice(0, 4).join("/") : "", unknown = "";
  // An unknown folder: a warning, the whole repository at depth 3.
  const at = d => groupMap(files, d).some(m => m.name === wanted);
  let depth = 3;
  if (wanted && !at(3)) {
    if (at(wanted.split("/").length)) depth = wanted.split("/").length;
    else {
      unknown = folder;   // the name asked for, not its parent at depth 4
      wanted = "";
      history.replaceState(null, "", mapHref(repo));
    }
  }
  const id = "depth", range = el("input", { type: "range", id, min: 1, max: 4, value: depth }), out = el("output", { for: id });
  const stage = el("div", { class: "map-stage" }), canvas = el("div", { class: "map-canvas" }, stage);
  const { fit, center } = panZoom(canvas, stage);
  const side = el("aside", { class: "map-side", "aria-label": "Dossiers" });
  const nodeOf = new Map();   // folder name -> box of the diagram
  // The code of a file, in the place of the diagram (the diagram stays behind it).
  // Its address is the one of its folder with "?f=<path>": it can be copied.
  const code = el("section", { class: "code-view", hidden: true, "aria-label": "Code" });
  let reading = "";
  const fileHref = path => mapHref(repo, moduleOf(path, +range.value)) + "?f=" + encodeURIComponent(path);
  const closeFile = () => {
    if (!reading) return;
    history.replaceState(null, "", mapHref(repo, moduleOf(reading, +range.value)));
    reading = "";
    code.hidden = true;
    code.replaceChildren();
  };
  const openFile = async path => {
    reading = path;
    history.replaceState(null, "", fileHref(path));
    const where = el("b", {}, path);
    code.replaceChildren(el("header", { class: "code-head" }, where, el("span", { class: "code-tools" }, el("button", { type: "button", onclick: closeFile }, "Fermer"))),
      el("p", { class: "meta code-wait" }, "Lecture du fichier…"));
    code.hidden = false;
    let text;
    try {
      ({ text } = await api("api/code?repo=" + encodeURIComponent(repo) + "&path=" + encodeURIComponent(path)));
    } catch (e) {
      if (reading !== path) return;
      const why = { secret: "Fichier non montré : son nom ou son contenu ressemble à un secret.", "too big": "Fichier non montré : il dépasse 512 Kio.", "no such file": "Ce fichier n'existe pas dans la carte." }[e.message];
      code.lastChild.replaceWith(el("p", { class: "callout avertissement code-wait" }, why || "La demande a échoué : " + e.message));
      return;
    }
    if (reading !== path) return;   // another file was opened meanwhile
    const count = text.endsWith("\n") ? text.split("\n").length - 1 : text.split("\n").length;
    const edit = r.edit_url && el("a", { class: "button", href: r.edit_url + path.split("/").map(encodeURIComponent).join("/"), target: "_blank", rel: "noopener noreferrer", title: "Ouvrir ce fichier dans l'éditeur de la forge" }, "Modifier");
    code.replaceChildren(
      el("header", { class: "code-head" }, where, el("span", { class: "meta num" }, plural(count, "ligne", "lignes")),
        el("span", { class: "code-tools" }, edit, copyButton(location.href, where), el("button", { type: "button", onclick: closeFile }, "Fermer"))),
      el("div", { class: "code-body" },
        el("pre", { class: "gutter", "aria-hidden": "true" }, Array.from({ length: count }, (_, i) => i + 1).join("\n")),
        el("pre", { class: "src" }, el("code", {}, highlight(text, path.split(".").pop().toLowerCase())))));
    code.querySelector(".code-body").focus?.();
  };
  // A box and its folder in the panel point at each other: one is chosen, the other follows.
  const choose = (name, from) => {
    stage.querySelectorAll(".node.chosen").forEach(n => n.classList.remove("chosen"));
    const node = nodeOf.get(name), block = side.querySelector('details[data-module="' + CSS.escape(name) + '"]');
    node?.classList.add("chosen");
    if (from === "diagram" && block) { block.open = true; block.scrollIntoView({ block: "start", behavior: "smooth" }); }
    if (from === "panel" && node) center(node);
    // the address follows the folder, without a new entry in the history: it can be copied.
    // The file on screen stays if it is in that folder.
    if (reading && moduleOf(reading, +range.value) !== name) closeFile();
    history.replaceState(null, "", reading ? fileHref(reading) : mapHref(repo, name));
  };
  const draw = () => {
    const mods = groupMap(files, +range.value), shown = linked(mods);
    out.textContent = range.value;
    nodeOf.clear();
    side.replaceChildren(el("h2", {}, plural(mods.length, "dossier", "dossiers")),
      unknown && el("p", { class: "callout avertissement" }, "Dossier inconnu : " + unknown + ". La carte montre tout le dépôt."),
      el("p", { class: "meta" }, shown.length ? "Le schéma montre " + plural(shown.length, "dossier lié", "dossiers liés") + ", les plus gros d'abord. Cette liste les montre tous." : "Aucun lien à cette profondeur : la liste montre tous les dossiers."),
      ...mods.map(m => {
        const b = moduleBlock(m, repo, mods[0]?.lines || 1, summaries[m.name], openFile);
        b.addEventListener("toggle", () => { if (b.open) choose(m.name, "panel"); });
        return b;
      }));
    if (!shown.length) {
      stage.replaceChildren(el("p", { class: "callout note" }, "Aucun lien entre ces dossiers à cette profondeur. Change la profondeur, ou lis la liste à droite."));
      stage.style.transform = "";
    } else {
      const box = el("div", { class: "mermaid" });
      box.dataset.source = mapDiagram(shown);
      // After each drawing (also after a change of light/dark theme): boxes made
      // clickable, the sentence of the folder as a tooltip, the whole diagram in the frame.
      box.onDrawn = () => {
        if (!box.isConnected) return;   // replaced meanwhile (depth changed)
        for (const node of box.querySelectorAll("g.node")) {
          const m = shown[+(/flowchart-m(\d+)-/.exec(node.id)?.[1] ?? -1)];
          if (!m) continue;
          nodeOf.set(m.name, node);
          const tip = document.createElementNS("http://www.w3.org/2000/svg", "title");
          tip.textContent = m.name + (summaries[m.name] ? "\n" + summaries[m.name] : "");
          node.prepend(tip);
          node.dataset.module = m.name;
        }
        // A diagram much taller (or wider) than the frame is drawn once more in the
        // other direction: a playbook that calls 17 roles makes a column in "LR".
        const svg = box.querySelector("svg"), vb = svg?.viewBox.baseVal;
        const shape = vb?.width ? (vb.width / vb.height) / (canvas.clientWidth / Math.max(1, canvas.clientHeight)) : 1;
        if (!box.dataset.turned && (shape < 0.4 || shape > 2.5)) {
          box.dataset.turned = "1";
          box.dataset.source = box.dataset.source.replace(/^flowchart (LR|TB)/, (_, d) => "flowchart " + (d === "LR" ? "TB" : "LR"));
          drawDiagram(box, box.dataset.source).then(box.onDrawn);
          return;
        }
        fit(true);
        const node = wanted && nodeOf.get(wanted);
        if (node) { node.classList.add("chosen"); center(node); }
        wanted = "";
      };
      stage.replaceChildren(box);
      drawDiagram(box, box.dataset.source).then(box.onDrawn);
    }
    // the folder of the address: open in the panel; its box (if any) is centered once drawn
    const block = wanted && side.querySelector('details[data-module="' + CSS.escape(wanted) + '"]');
    if (block) { block.open = true; requestAnimationFrame(() => block.scrollIntoView({ block: "start" })); }
  };
  range.addEventListener("input", () => { closeFile(); wanted = unknown = ""; history.replaceState(null, "", mapHref(repo)); draw(); });
  canvas.addEventListener("click", ev => {
    const g = ev.target.closest?.("g.node");
    if (g?.dataset.module && canvas.dataset.dragged !== "1") choose(g.dataset.module, "diagram");
  });
  const help = "Carte refaite à chaque visite depuis le clone du dépôt (toutes les 10 minutes). Un lien est un import entre deux fichiers : Rust, Python, TypeScript, JavaScript, Ansible et modules Tofu. Une flèche porte le nombre d'imports. La phrase d'un dossier est écrite par Claude (Haiku). Molette : zoom. Glisser : déplacer. Double-clic ou « Ajuster » : tout le schéma. Clic sur une boîte : son dossier à droite. Clic sur un fichier du dossier : son code au milieu, en lecture seule.";
  view.replaceChildren(
    el("header", { class: "map-head" },
      el("div", {}, el("p", { class: "eyebrow" }, r.title + " · code"), el("h1", {}, "Comprendre " + r.title),
        el("p", { class: "meta" }, plural(files.length, "fichier", "fichiers") + " de code, " + fmt(lines) + " lignes, " + fmt(links) + " " + (links > 1 ? "liens" : "lien") + " entre fichiers. ",
          el("details", { class: "help" }, el("summary", {}, "Comment lire cette carte ?"), el("p", {}, help)))),
      el("div", { class: "control" }, el("label", { for: id }, "Profondeur des dossiers"), range, out,
        // the language of the sentences of the folders (Claude writes both)
        langButtons("Langue des résumés", lang, { fr: "hand", en: "auto" }, () => route()))),
    canvas, code, side);
  draw();
  // the file of the address, if its folder is on the map
  if (file && wanted && moduleOf(file, +range.value) === wanted) openFile(file);
  scrollTo(0, 0);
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
      el("a", { class: "code-map", href: "#/c/" + r.name, ...(r.name === repo && !path ? { "aria-current": "page" } : {}) }, "Comprendre le code"),
      sorted.filter(([d]) => d.split("/").length < 3).map(block),
      code.length > 0 && el("details", { class: "dir others", open: code.some(([, list]) => here(list)) },
        el("summary", {}, "Dossiers du code (" + code.reduce((n, [, list]) => n + list.length, 0) + ")"), code.map(block)),
      old.length > 0 && el("details", { class: "dir archives", open: r.name === repo && old.some(f => f.path === path) },
        el("summary", {}, "Archives (" + old.length + ")"), old.map(f => link(r, f))));
  }));
}

async function route() {
  const hash = location.hash;
  document.body.classList.remove("navopen", "wide");
  mapObserver?.disconnect();
  try {
    if (hash.startsWith("#/d/")) {
      const rest = hash.slice(4), cut = rest.indexOf("/");
      const repo = rest.slice(0, cut), path = decodeURIComponent(rest.slice(cut + 1));
      if (!repoOf(repo)) throw new Error("no such doc");
      nav(repo, path);
      await showDoc(repo, path);
    } else if (hash.startsWith("#/c/")) {
      const [where, file = ""] = hash.slice(4).split("?f=");
      const rest = decodeURIComponent(where), cut = rest.indexOf("/");
      const repo = cut < 0 ? rest : rest.slice(0, cut);
      if (!repoOf(repo)) throw new Error("no such doc");
      nav(repo);
      await showMap(repo, cut < 0 ? "" : rest.slice(cut + 1), decodeURIComponent(file));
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

addEventListener("hashchange", async () => {
  if (OUTDATED) return location.reload();
  await route();
  if (OUTDATED) location.reload();
});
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
