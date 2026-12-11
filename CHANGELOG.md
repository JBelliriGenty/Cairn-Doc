# Changelog

## 0.14.0 — 2026-12-11

- The search also reads the machine translations. Such a result says
  « EN (auto) » and opens the doc in that language.
- The sentence of a folder (code map) in French or English: the summaries file
  may hold `"en"` beside `"text"`, `/api/map?lang=en` gives it (the French one
  when it is missing). The map has a FR | EN switch, same choice as the docs.

## 0.13.0 — 2026-12-10

- A doc in two languages. `x.md` and its siblings `x.fr.md`, `x.en.md` are one
  doc, with one entry in the menu (the French version first). `x.md` has the
  language its sibling lacks: with `x.en.md` it is French, with `x.fr.md`
  (a common way upstream) it is English.
- The page opens a doc in French, with a FR | EN switch when the doc has both.
  The choice is kept in the browser. A missing language shows the doc as it
  is, with a note.
- New key `translations_dir`: machine translations of the docs written in one
  language (`<dir>/<repo>.json` and `<dir>/<repo>/<path>.<lang>.md`, written by
  `summarize.py --translate`). Shown with « (auto) » and a note; a version
  written by hand always comes first.
- A search result says the language of its file.

## 0.12.0 — 2026-12-01

- Each answer carries `X-Doc-Version`. A page left open when a new version is
  deployed reloads itself on the next move (a link, a search): no more Ctrl+F5.

## 0.11.0 — 2026-11-29

- Readers by repository. New key `admin_groups`: its members read every
  repository. `repos[].groups`: the other groups that read this one. Someone
  else does not see it at all (menu, search, docs, code map, code, images).
  Without `admin_groups`, everyone who gets in reads everything, as before.

## 0.10.0 — 2026-11-27

- A click on a file of a folder (code map) shows its code in the middle of the
  page, read-only, with line numbers and colors (comments, strings, numbers,
  key words, type names, YAML keys). Every file of the folder can be opened:
  past the 12 largest, they are in « et N autres fichiers ».
- Its address is the one of its folder with `?f=<path>`: copy it, or use the
  « Copier » button. « Fermer » goes back to the diagram.
- `repos[].edit_url` (optional): address of the editor of the forge; the path
  of the file goes after it. The code view then has a « Modifier » link.
- New `/api/code`: same guard as the map (only files of the map), 512 KiB at
  most. Never shown: a file whose name says secret (`secret`, `sops`,
  `password`, `token`, `.env`…), or whose text holds a private key or a
  SOPS-encrypted value.

## 0.9.0 — 2026-11-27

- Python imports in the code map: `from pkg import mod` leads to the submodule
  `pkg/mod.py` when there is one, else to the package; `from . import x` leads
  to the package (`__init__.py`) when `x` is no file.
- Absolute Python imports are also looked for in the `src/` folder beside each
  parent folder (the "src layout": `tests/` beside `src/`).
- Each folder of the panel shows its link and a « Copier » button.

## 0.8.0 — 2026-11-27

- A link to a folder of the code map: `#/c/<repo>/<folder>` opens the map with
  the folder open in the panel and its box centered in the diagram. Depth 3
  when the folder is a block there, else the depth of the folder (deeper than
  4: its parent at depth 4). The chosen box stays centered when the window
  changes size.
- Choosing a folder (box or panel) puts its link in the address bar, without
  a new entry in the history: copy it from there. Changing the depth goes
  back to the link of the repository.
- An unknown folder shows a warning above the list, with the whole repository at depth 3.
- A folder without a box in the diagram (no import at that depth, or not
  among the 18 largest) opens in the panel only.
- In a doc, a mention `#/c/…` (alone or after the address of the site) is a
  link, and so is a Markdown link `[…](#/c/…)`.

## 0.7.0 — 2026-11-27

- A doc shows the tickets of Cairn Plan that name it: « docs/36 » for a
  numbered doc, « ADR 0083 » for a decision, else the path of the file. Open
  tickets first; the box is open when 1 to 5 are open.
- The browser reads them from Cairn Plan (`/api/search`) with the session of
  the person: only the projects that person sees. Needs Cairn Plan 0.37 with
  `search_origins` set to the address of Cairn Doc. The page allows that
  address in `connect-src`.
- `repos[].project` (optional): the key of the Cairn Plan project of a
  repository; its docs show the tickets of that project only.

## 0.6.0 — 2026-11-27

- « Comprendre le code » takes the whole page: the diagram in the middle, the
  folders in a panel on the right, the menu of the docs on the left. Under
  1100 px, the panel goes under the diagram.
- Inside the diagram: wheel = zoom at the pointer, drag = move, buttons + − and
  « Ajuster » (whole diagram), double click = whole diagram. It opens at a
  readable size (75 % at least), and follows a resize of the window.
- A click on a box opens its folder in the panel; opening a folder in the
  panel centers its box. The sentence of a folder is the tooltip of its box.
- A diagram much taller or wider than the frame is drawn in the other direction.

## 0.5.0 — 2026-11-27

- « Comprendre le code » shows one sentence per folder, under its name.
  The sentences come from `<summaries_dir>/<repo>.json` (new optional key
  `summaries_dir`), written by a job beside the tool. In the infra, that job
  is `summarize.py` (Claude Haiku), run after each update of the clones, for
  the folders whose git tree changed.

## 0.4.0 — 2026-11-27

- « Comprendre le code » reads Ansible and Tofu links: roles of a play and of
  `meta` dependencies, `include_role` / `import_role`, `import_playbook`,
  `include_tasks` / `import_tasks`, and `source = "./…"` of a Tofu module.
  A role is shown by its `tasks/main.yml` (else `meta`, else `defaults`).
  A name built with `{{ }}` is known only at run time: left out.

## 0.3.0 — 2026-11-27

- « Comprendre le code » (one page per repository, `#/c/<repo>`): the files of
  code grouped by folder, with their lines and the imports between folders.
  A cursor sets the depth of the folders. A Mermaid diagram shows the largest
  folders and the links between them; the list shows them all, with their docs.
- Built by the server at each visit from the clone (`/api/map`): no CI step,
  no generated file in the repositories. Imports are read for Rust (`mod`,
  `use crate::`), Python (`import`, `from`) and TypeScript/JavaScript
  (relative paths and `@/`).

## 0.2.1 — 2026-11-23

- A front matter (YAML between two `---` at the top of a doc) is shown as a block
  of YAML. It was read as a rule, then as a level 2 heading.
- HTML comments (`<!-- … -->`) are hidden, as the forges do. They were shown as text.
- The title of a doc is looked for in its first 200 lines (after a long front matter).

## 0.2.0 — 2026-11-23

- Archives: a dated journal (`*-journal.md`) or a doc whose title says
  « archivé », « arrêté le », « démonté » or « abandonné » goes to a closed
  « Archives » block at the end of its repository in the menu.
- An archive opens with a note, and a link to the doc up to date when it is a journal.
- Search shows the docs up to date first, then the archives, marked as such.
- Home page: docs up to date and archives counted apart.
- Menu: folders 3 levels deep or more (README of a tool) go to a closed
  « Dossiers du code » block; the `docs` folder is open in the repository on screen.

## 0.1.0 — 2026-11-23

First version, shown as a demo.

- Docs of several local clones, by repository and by folder.
- Markdown and Mermaid diagrams, Copy button on each block of code.
- Search of a word in all the docs.
- Plain mentions become links: `docs/21`, `ADR 0083`, ticket keys.
- Step cursor on a numbered procedure of 3 steps or more.
- Measure of long sentences and long paragraphs for each doc.
- Callouts: a paragraph that starts with « Avertissement : », « Attention : »
  or « Note : ».
