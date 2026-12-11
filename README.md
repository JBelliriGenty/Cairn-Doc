# Cairn Doc

One place to read and search the Markdown docs of several git repositories.
One binary, no database, read-only.

- Reads local clones. A `git pull` in a clone is seen at the next request.
- Draws Markdown and Mermaid diagrams (Mermaid is served by the tool, no CDN).
- Searches a word in all the docs.
- Makes plain mentions clickable: `docs/21`, `ADR 0083`, a ticket key such
  as `SHOP-51` (link to Cairn Plan).
- Gives a numbered procedure a step cursor.
- Measures two rules of simplified technical writing: sentences of 25 words
  at most, paragraphs of 6 sentences at most. It measures; it does not block.
- Maps the code of each repository: folders, lines and the imports between
  them (Rust, Python, TypeScript/JavaScript, Ansible, Tofu modules), as a
  diagram and a list. Built
  from the clone at each visit. A click on a file shows its code, read-only
  and colored, with a « Modifier » link to the forge if `edit_url` is set
  (files over 512 KiB and files that look secret are never shown). With
  `summaries_dir`, one sentence per folder is shown, read from
  `<summaries_dir>/<repo>.json` (`{"folder": {"text": "..."}}`).
- Shows a doc in French or English: `x.md` with `x.en.md` (or `x.fr.md`) is
  one doc with a FR | EN switch, French first. With `translations_dir`, a doc
  written in one language also gets its machine translation, read from
  `<translations_dir>/<repo>.json` (`{"path": {"from": "fr", "to": "en"}}`)
  and `<translations_dir>/<repo>/<path>.<to>.md`.

## Sign-in

The tool has no password. It answers only to a trusted reverse proxy that
sets `Remote-User` (and `Remote-Groups`), as Cairn Plan does.

## Configuration

`/etc/cairn-doc/config.json` (or the first argument):

```json
{
  "listen": "127.0.0.1:9096",
  "trusted_proxies": ["127.0.0.1"],
  "require_groups": ["doc-users"],
  "plan_url": "https://plan.example.org",
  "ticket_keys": ["SHOP", "WEB"],
  "repos": [
    { "name": "infra", "title": "Infrastructure", "path": "/repos/infra" }
  ]
}
```

| Key | Meaning |
|---|---|
| `listen` | Address and port. Default: `127.0.0.1:9096`. |
| `trusted_proxies` | Addresses allowed to set the identity. Required. |
| `require_groups` | If set, the person must be in one of these groups. |
| `admin_groups` | If set, only its members read every repository; the others read the repositories whose `groups` hold one of theirs. |
| `plan_url` | Address of Cairn Plan. Empty: ticket keys are not links. |
| `ticket_keys` | Project keys that are read as tickets. |
| `repos` | Clones to read: `name` (letters, digits, `-`, `_`), `title`, `path`. |

An unknown key stops the tool at start.

## What is read

Every `.md` file of a clone, and the images (`png`, `jpg`, `gif`, `webp`)
that a doc shows. Hidden folders, `node_modules`, `target`, `vendor` and
symbolic links are left out. A path that is not in this list is refused.

The raw HTML of a doc is shown as text. Only `<br>` is kept.

## Install

```sh
docker run -d --name cairn-doc --restart unless-stopped \
  -p 127.0.0.1:9096:9096 \
  -v "$PWD/config.json:/etc/cairn-doc/config.json:ro" \
  -v /srv/clones/infra:/repos/infra:ro \
  ghcr.io/jbellirigenty/cairn-doc:latest
```

In the container, set `listen` to `0.0.0.0:9096` (the published port is bound
to the host's loopback by `-p`).
Put a reverse proxy that signs people in in front of it. Every key of the
configuration is described in [docs/configuration.md](docs/configuration.md).

## Build

```sh
docker build -t cairn-doc .     # runs the tests
```
