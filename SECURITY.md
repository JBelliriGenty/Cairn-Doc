# Security

Please report a vulnerability privately, through GitHub's "Report a
vulnerability" button on the Security tab of this repository, not in a
public issue. You will get an answer within a week.

Only the latest release is maintained.

- **The reverse proxy is the sign-in.** Cairn Doc believes the `Remote-User` / `Remote-Groups`
  headers only from the addresses in `trusted_proxies`. The proxy must overwrite them, and nothing
  but the proxy must reach the port.
- **Read-only.** The tool never writes to a clone. Mount clones with `:ro`.
- **No secrets in docs.** Everything readable in a clone is shown to everyone allowed in.
- **Code view.** The text of a file of the code map is shown to everyone allowed in. A name with
  `secret`, `sops`, `password`, `token`, `.env`… and a text with a private key or a SOPS value are
  refused, but this is a safety net, not a scanner: keep secrets out of the clones.
