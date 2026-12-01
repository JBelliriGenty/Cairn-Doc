# Configuration reference

Everything Cairn Doc reads, key by key. The [README](../README.md) explains
what it does; this page is what you edit.

Cairn Doc reads one JSON file, given as its first argument
(`/etc/cairn-doc/config.json` in the Docker image). It keeps no state: no
database, no cache on disk.

```json
{
  "listen": "10.0.0.5:9096",
  "trusted_proxies": ["10.0.0.2"],
  "require_groups": ["doc-admins", "shop-readers"],
  "admin_groups": ["doc-admins"],
  "plan_url": "https://plan.example.org",
  "ticket_keys": ["SHOP", "WEB"],
  "repos": [
    { "name": "infra", "title": "Infrastructure", "path": "/repos/infra",
      "edit_url": "https://git.example.org/ops/infra/_edit/main/" },
    { "name": "shop", "title": "Shop", "path": "/repos/shop", "groups": ["shop-readers"] }
  ]
}
```

| Key | Default | |
|---|---|---|
| `listen` | `127.0.0.1:9096` | Address and port, plain HTTP. TLS is the proxy's job. |
| `trusted_proxies` | none, required | IP addresses of the reverse proxies whose identity headers are believed. A request from any other address is refused (403), whatever its headers. |
| `require_groups` | `[]` | If not empty, only people in one of these groups (header `Remote-Groups`) get in. |
| `admin_groups` | `[]` | People in one of these groups read every repository. Others read only the repositories whose `groups` hold one of theirs. Empty: everyone who gets in reads every repository. |
| `plan_url` | empty | Address of a [Cairn Plan](https://github.com/JBelliriGenty/Cairn-Plan). Empty: ticket keys are plain text. |
| `ticket_keys` | `[]` | Project keys read as tickets: `SHOP-51` becomes a link to `<plan_url>/#/t/SHOP-51`. |
| `repos` | none | The clones to read. Each one has a `name` (letters, digits, `-`, `_`), a `title` and a `path`, and may have a `project`: the key of its Cairn Plan project (A-Z, 0-9). The docs of that repository then show the tickets of that project only. It may also have an `edit_url`: the address of the editor of the forge, the path of a file goes after it (Forgejo or Gitea: `https://<forge>/<org>/<repo>/_edit/<branch>/`; GitHub: `https://github.com/<org>/<repo>/edit/<branch>/`). The code view then shows a « Modifier » link. It may also have `groups`: people in one of these groups read it, besides `admin_groups`. A repository someone cannot read is absent from the menu, the search, the code map and the files, as if it did not exist. |

An unknown key stops the tool at start, with the key named.

## Repositories

Mount each clone read-only. Cairn Doc never writes to it. To publish an
update, run `git pull` in the clone (a cron job does it well): the next
request sees the new files.

```sh
docker run -d --name cairn-doc --restart unless-stopped \
  -p 127.0.0.1:9096:9096 \
  -v "$PWD/config.json:/etc/cairn-doc/config.json:ro" \
  -v /srv/clones/infra:/repos/infra:ro \
  cairn-doc
```

The container runs as `nobody`: the clones must be readable by everyone.
In the image the tool must listen on an address the proxy reaches, for
example `0.0.0.0:9096` with `--network host` or a published port, and the
firewall must let only the proxy in.

## What is read

- Every `.md` file of a clone, and the images (`png`, `jpg`, `gif`, `webp`) a doc shows.
- Left out: hidden folders, `node_modules`, `target`, `vendor`, symbolic links.
- For the code map and the code view: the files of code (see the README). A file over 512 KiB, a file whose name says secret, and a text that holds a private key or a SOPS-encrypted value are never shown.
- Any other path is refused.
- The raw HTML of a doc is shown as text. Only `<br>` is kept. HTML comments and a YAML front matter are handled as the forges do.

## Archives

A dated journal (`*-journal.md`) or a doc whose title says « archivé »,
« arrêté le », « démonté » or « abandonné » goes to a closed « Archives »
block at the end of its repository. These words are French on purpose: the
tool was written for French docs.

## Sign-in

There is no login page. Put the tool behind a reverse proxy that signs
people in (Authelia, Authentik, oauth2-proxy…) and overwrites `Remote-User`
and `Remote-Groups` on every request. Nothing but the proxy may reach
`listen`.
