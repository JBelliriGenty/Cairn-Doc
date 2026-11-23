# Changelog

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
