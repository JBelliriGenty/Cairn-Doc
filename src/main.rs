//! cairn-doc: reads the Markdown files of local clones of git repositories and
//! shows them in one place. Read-only, no database: every request reads the
//! files again, so a `git pull` in a clone is seen at once.
//! Sign-in is left to a reverse proxy (same rule as cairn-plan).

use pulldown_cmark::{html, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use tiny_http::{Header, Request, Response, Server};

const INDEX: &str = include_str!("../www/index.html");
const JS: &str = include_str!("../www/doc.js");
const CSS: &str = include_str!("../www/doc.css");
const ICON: &str = include_str!("../www/icon.svg");
const MERMAID_PATH: &str = "/mermaid-11.12.0.min.js";
const MERMAID: &str = include_str!("../www/mermaid-11.12.0.min.js");

const KEYS: [&str; 6] = ["listen", "trusted_proxies", "require_groups", "plan_url", "ticket_keys", "repos"];
const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
/// A sentence longer than this is counted as long (the house rule for an explanation).
const LONG_SENTENCE: usize = 25;
/// A paragraph with more sentences than this is counted as long.
const LONG_PARAGRAPH: usize = 6;
const MAX_HITS: usize = 300;

struct Repo {
    name: String,
    title: String,
    path: PathBuf,
}

struct Config {
    listen: String,
    trusted_proxies: Vec<String>,
    require_groups: Vec<String>,
    plan_url: String,
    ticket_keys: Vec<String>,
    repos: Vec<Repo>,
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn config(v: &Value) -> Config {
    for k in v.as_object().expect("the configuration is a JSON object").keys() {
        assert!(KEYS.contains(&k.as_str()), "unknown key in the configuration: {k}");
    }
    let repos: Vec<Repo> = v["repos"]
        .as_array()
        .expect("repos: a list of {name, title, path}")
        .iter()
        .map(|r| {
            let name = r["name"].as_str().expect("repos[].name").to_string();
            assert!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "repos[].name: letters, digits, - and _ only: {name}");
            Repo { title: r["title"].as_str().unwrap_or(&name).to_string(), path: PathBuf::from(r["path"].as_str().expect("repos[].path")), name }
        })
        .collect();
    let cfg = Config {
        listen: v["listen"].as_str().unwrap_or("127.0.0.1:9096").to_string(),
        trusted_proxies: strings(v, "trusted_proxies"),
        require_groups: strings(v, "require_groups"),
        plan_url: v["plan_url"].as_str().unwrap_or("").trim_end_matches('/').to_string(),
        ticket_keys: strings(v, "ticket_keys"),
        repos,
    };
    assert!(!cfg.trusted_proxies.is_empty(), "trusted_proxies is empty: nobody could sign in");
    assert!(!cfg.repos.is_empty(), "repos is empty: nothing to show");
    cfg
}

/// Files of a repository with one of these extensions, as paths relative to its root
/// ("/" separators, sorted). Hidden folders, build folders and symbolic links are left
/// out. This list is also the guard of every read: a path that is not in it is refused.
fn files(root: &Path, exts: &[&str]) -> Vec<String> {
    fn walk(dir: &Path, rel: &str, exts: &[&str], out: &mut Vec<String>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let Ok(kind) = e.file_type() else { continue };   // not followed: a link is neither
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if kind.is_dir() {
                if !name.starts_with('.') && !["node_modules", "target", "vendor"].contains(&name.as_str()) {
                    walk(&e.path(), &path, exts, out);
                }
            } else if kind.is_file() && name.rsplit_once('.').is_some_and(|(_, x)| exts.contains(&x.to_lowercase().as_str())) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, "", exts, &mut out);
    out.sort();
    out
}

/// The file, only if it is one of the listed files of the repository.
fn read(repo: &Repo, path: &str, exts: &[&str]) -> Option<Vec<u8>> {
    if !files(&repo.path, exts).iter().any(|f| f == path) {
        return None;
    }
    fs::read(repo.path.join(path)).ok()
}

fn title(text: &str, path: &str) -> String {
    // 200 lines: the title may come after a long front matter (YAML between two ---)
    text.lines()
        .take(200)
        .find_map(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_string())
        .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string())
}

/// A doc kept for history: a dated journal, or a doc whose title says it is retired.
/// It stays readable and searchable, in the "Archives" of its repository.
fn archived(path: &str, title: &str) -> bool {
    let t = title.to_lowercase();
    path.ends_with("-journal.md") || ["archivé", "arrêté le", "démonté", "abandonné"].iter().any(|w| t.contains(w))
}

fn is_br(s: &str) -> bool {
    matches!(s.trim().to_lowercase().as_str(), "<br>" | "<br/>" | "<br />")
}

fn events(md: &str) -> impl Iterator<Item = Event<'_>> {
    Parser::new_ext(
        md,
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS,
    )
}

/// Markdown to HTML. The raw HTML of a doc is shown as text (a line break excepted):
/// the page can then set this HTML as it is. An HTML comment is a note of the author:
/// hidden, as the forges do. A front matter (YAML between two --- at the top) is shown
/// as a block of YAML.
fn render(md: &str) -> String {
    let mut out = String::new();
    let mut comment = false;   // inside a comment that spans several lines
    html::push_html(
        &mut out,
        events(md).filter_map(|e| match e {
            Event::Start(Tag::MetadataBlock(_)) => Some(Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced("yaml".into())))),
            Event::End(TagEnd::MetadataBlock(_)) => Some(Event::End(TagEnd::CodeBlock)),
            Event::Html(s) | Event::InlineHtml(s) if comment || s.trim_start().starts_with("<!--") => {
                comment = !s.contains("-->");
                None
            }
            Event::Html(s) | Event::InlineHtml(s) if is_br(&s) => Some(Event::HardBreak),
            Event::Html(s) | Event::InlineHtml(s) => Some(Event::Text(s)),
            e => Some(e),
        }),
    );
    out
}

/// How the prose of a doc follows two rules of simplified technical writing:
/// short sentences, short paragraphs. Headings, tables and code are not prose.
/// A measure, not a gate.
fn ste(md: &str) -> Value {
    let (mut sentences, mut long, mut paragraphs, mut long_paragraphs) = (0usize, 0usize, 0usize, 0usize);
    let mut examples: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut skip = 0usize;
    let mut flush = |buf: &mut String| {
        let mut count = 0;
        let mut start = 0;
        let chars: Vec<(usize, char)> = buf.char_indices().collect();
        for (i, &(at, c)) in chars.iter().enumerate() {
            let end = i + 1 == chars.len();
            if end || (matches!(c, '.' | '!' | '?') && chars[i + 1].1.is_whitespace()) {
                let s = buf[start..at + c.len_utf8()].trim();
                start = at + c.len_utf8();
                let words = s.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
                if words == 0 {
                    continue;
                }
                count += 1;
                if words > LONG_SENTENCE {
                    long += 1;
                    if examples.len() < 40 {
                        examples.push(format!("{} ({words} mots)", s.chars().take(200).collect::<String>()));
                    }
                }
            }
        }
        if count > 0 {
            sentences += count;
            paragraphs += 1;
            if count > LONG_PARAGRAPH {
                long_paragraphs += 1;
            }
        }
        buf.clear();
    };
    for e in events(md) {
        match e {
            Event::Start(Tag::CodeBlock(_) | Tag::Heading { .. } | Tag::Table(_) | Tag::MetadataBlock(_)) => {
                flush(&mut buf);
                skip += 1;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::Heading(_) | TagEnd::Table | TagEnd::MetadataBlock(_)) => {
                skip -= 1;
                buf.clear();
            }
            Event::Start(Tag::Paragraph | Tag::Item | Tag::List(_) | Tag::BlockQuote(_))
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::List(_) | TagEnd::BlockQuote(_)) => flush(&mut buf),
            Event::Text(s) if skip == 0 => buf.push_str(&s),
            Event::Code(_) if skip == 0 => buf.push_str("code"),   // a command is one word
            Event::SoftBreak | Event::HardBreak if skip == 0 => buf.push(' '),
            _ => {}
        }
    }
    flush(&mut buf);
    json!({ "sentences": sentences, "long_sentences": long, "paragraphs": paragraphs, "long_paragraphs": long_paragraphs,
            "max_words": LONG_SENTENCE, "max_sentences": LONG_PARAGRAPH, "examples": examples })
}

fn text_of(repo: &Repo, path: &str) -> Option<String> {
    read(repo, path, &["md"]).map(|b| String::from_utf8_lossy(&b).into_owned())
}

fn list(cfg: &Config, user: &str) -> Value {
    let repos: Vec<Value> = cfg
        .repos
        .iter()
        .map(|r| {
            let docs: Vec<Value> = files(&r.path, &["md"])
                .into_iter()
                .map(|p| {
                    let t = fs::read(r.path.join(&p)).map(|b| title(&String::from_utf8_lossy(&b), &p)).unwrap_or_else(|_| p.clone());
                    json!({ "archived": archived(&p, &t), "path": p, "title": t })
                })
                .collect();
            json!({ "name": r.name, "title": r.title, "files": docs })
        })
        .collect();
    json!({ "user": user, "version": env!("CARGO_PKG_VERSION"), "plan_url": cfg.plan_url, "ticket_keys": cfg.ticket_keys, "repos": repos })
}

/// Lines that contain the words typed, whatever the case. ponytail: every file is
/// read at each search (about 3 MB today, a few ms); an index if the docs grow tenfold.
fn search(cfg: &Config, q: &str) -> Value {
    let q = q.trim().to_lowercase();
    let mut docs: Vec<Value> = Vec::new();
    let (mut total, mut more) = (0usize, false);
    if q.chars().count() < 2 {
        return json!({ "docs": docs, "total": 0, "more": false });
    }
    'all: for r in &cfg.repos {
        for p in files(&r.path, &["md"]) {
            let Ok(bytes) = fs::read(r.path.join(&p)) else { continue };
            let text = String::from_utf8_lossy(&bytes);
            let hits: Vec<Value> = text
                .lines()
                .enumerate()
                .filter(|(_, l)| l.to_lowercase().contains(&q))
                .map(|(i, l)| json!({ "line": i + 1, "text": l.trim().chars().take(240).collect::<String>() }))
                .collect();
            if hits.is_empty() {
                continue;
            }
            if total + hits.len() > MAX_HITS {
                more = true;
                break 'all;
            }
            total += hits.len();
            let t = title(&text, &p);
            docs.push(json!({ "repo": r.name, "path": p, "archived": archived(&p, &t), "title": t, "hits": hits }));
        }
    }
    // the docs up to date first, the archives after (stable: repository order kept)
    docs.sort_by_key(|d| d["archived"].as_bool() == Some(true));
    json!({ "docs": docs, "total": total, "more": more })
}

/// Value of a key of the query string, decoded.
fn param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        if k != key {
            return None;
        }
        let b = v.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() => {
                    out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).ok()?, 16).ok()?);
                    i += 2;
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8(out).ok()
    })
}

fn header(r: &Request, name: &str) -> String {
    r.headers().iter().find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name)).map(|h| h.value.as_str().trim().to_string()).unwrap_or_default()
}

/// Who is asking, as told by a trusted proxy. None: not allowed in.
fn user(cfg: &Config, r: &Request) -> Option<String> {
    let ip = r.remote_addr()?.ip().to_string();
    if !cfg.trusted_proxies.contains(&ip) {
        return None;
    }
    let login = header(r, "Remote-User").to_lowercase();
    if login.is_empty() || login.len() > 64 || !login.chars().all(|c| c.is_ascii_alphanumeric() || "._-@".contains(c)) {
        return None;
    }
    let groups = header(r, "Remote-Groups");
    if !cfg.require_groups.is_empty() && !groups.split(',').any(|g| cfg.require_groups.iter().any(|w| w == g.trim())) {
        return None;
    }
    Some(login)
}

// The page alone gets `style-src 'unsafe-inline'`: Mermaid puts a <style> element and
// style attributes in each SVG it draws. `script-src` stays closed (`default-src 'self'`).
fn csp(ctype: &str) -> &'static str {
    if ctype == "text/html" {
        "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'"
    } else {
        "default-src 'self'; frame-ancestors 'none'"
    }
}

fn respond(r: Request, code: u16, body: Vec<u8>, ctype: &str, cache: &str) {
    let h = |k: &str, v: &str| Header::from_bytes(k, v).unwrap();
    let full = if ctype.starts_with("image/") && ctype != "image/svg+xml" { ctype.to_string() } else { format!("{ctype}; charset=utf-8") };
    let _ = r.respond(
        Response::from_data(body)
            .with_status_code(code)
            .with_header(h("Content-Type", &full))
            .with_header(h("Cache-Control", cache))
            .with_header(h("X-Content-Type-Options", "nosniff"))
            .with_header(h("Referrer-Policy", "no-referrer"))
            .with_header(h("Content-Security-Policy", csp(ctype))),
    );
}

fn reply(r: Request, code: u16, v: Value) {
    respond(r, code, v.to_string().into_bytes(), "application/json", "no-store");
}

fn handle(cfg: &'static Config, r: Request) {
    let path = r.url().split('?').next().unwrap_or("").to_string();
    let query = r.url().split_once('?').map_or(String::new(), |(_, q)| q.to_string());
    if path == "/healthz" {
        return respond(r, 200, b"ok".to_vec(), "text/plain", "no-store");
    }
    let Some(login) = user(cfg, &r) else {
        return reply(r, 403, json!({ "error": "not signed in" }));
    };
    let fixed = |r: Request, body: &str, ctype: &str| respond(r, 200, body.as_bytes().to_vec(), ctype, "no-cache");
    let repo = || param(&query, "repo").and_then(|n| cfg.repos.iter().find(|r| r.name == n));
    let file = param(&query, "path").unwrap_or_default();
    match path.as_str() {
        "/" => fixed(r, INDEX, "text/html"),
        "/doc.js" => fixed(r, JS, "text/javascript"),
        "/doc.css" => fixed(r, CSS, "text/css"),
        "/icon.svg" => fixed(r, ICON, "image/svg+xml"),
        MERMAID_PATH => respond(r, 200, MERMAID.as_bytes().to_vec(), "text/javascript", "public, max-age=31536000, immutable"),
        "/api/docs" => reply(r, 200, list(cfg, &login)),
        "/api/search" => reply(r, 200, search(cfg, &param(&query, "q").unwrap_or_default())),
        "/api/doc" => match repo().and_then(|rp| text_of(rp, &file)) {
            Some(md) => {
                let t = title(&md, &file);
                reply(r, 200, json!({ "archived": archived(&file, &t), "title": t, "html": render(&md), "ste": ste(&md) }))
            }
            None => reply(r, 404, json!({ "error": "no such doc" })),
        },
        "/raw" => match repo().and_then(|rp| read(rp, &file, &IMAGES)) {
            Some(bytes) => {
                let ext = file.rsplit('.').next().unwrap_or("").to_lowercase();
                respond(r, 200, bytes, &format!("image/{}", if ext == "jpg" { "jpeg" } else { &ext }), "no-cache")
            }
            None => reply(r, 404, json!({ "error": "no such file" })),
        },
        _ => reply(r, 404, json!({ "error": "not found" })),
    }
}

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "/etc/cairn-doc/config.json".into());
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let cfg: &'static Config = Box::leak(Box::new(config(&serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}")))));
    let server = Server::http(&cfg.listen).unwrap_or_else(|e| panic!("{}: {e}", cfg.listen));
    println!("cairn-doc {} on {}, {} repositories", env!("CARGO_PKG_VERSION"), cfg.listen, cfg.repos.len());
    for r in server.incoming_requests() {
        std::thread::spawn(move || handle(cfg, r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(tag: &str) -> Repo {
        let root = std::env::temp_dir().join(format!("cairn-doc-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("docs/img")).unwrap();
        fs::create_dir_all(root.join(".claude")).unwrap();
        fs::write(root.join("docs/01-a.md"), "# Stockage\n\nLe SLOG est sur le NAS.\n").unwrap();
        fs::write(root.join("docs/img/x.png"), [1u8, 2, 3]).unwrap();
        fs::write(root.join(".claude/skill.md"), "# hidden\n").unwrap();
        fs::write(root.join("secret.txt"), "no").unwrap();
        Repo { name: "iac".into(), title: "iac".into(), path: root }
    }

    #[test]
    fn only_listed_files_are_read() {
        let r = repo("read");
        assert_eq!(files(&r.path, &["md"]), ["docs/01-a.md"]);
        assert!(text_of(&r, "docs/01-a.md").is_some());
        for bad in ["../x.md", "docs/../docs/01-a.md", "/etc/passwd", ".claude/skill.md", "secret.txt", "docs/img/x.png", ""] {
            assert!(text_of(&r, bad).is_none(), "{bad}");
        }
        assert!(read(&r, "docs/img/x.png", &IMAGES).is_some());
        assert!(read(&r, "docs/01-a.md", &IMAGES).is_none());
        fs::remove_dir_all(&r.path).unwrap();
    }

    #[test]
    fn raw_html_of_a_doc_is_text() {
        let out = render("a<br>b <script>alert(1)</script>\n\n<img src=x onerror=alert(1)>\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(out.contains("<br />") && out.contains("<table>"));
        assert!(!out.contains("<script") && !out.contains("<img"), "{out}");
        assert!(out.contains("&lt;script&gt;"));
    }

    #[test]
    fn front_matter_is_yaml_and_comments_are_hidden() {
        let md = "---\nname: Cairn\ncolors: x\n---\n\n# Design System: Cairn\n\n<!-- note\nof the author -->\n\nText <!-- inline --> here.\n";
        let out = render(md);
        assert!(out.contains("<pre><code class=\"language-yaml\">name: Cairn"), "{out}");
        assert!(!out.contains("<h2>") && !out.contains("<hr"), "{out}");
        assert!(!out.contains("author") && !out.contains("inline"), "{out}");
        assert!(out.contains("<h1>Design System: Cairn</h1>") && out.contains("here."), "{out}");
        assert_eq!(title(md, "DESIGN.md"), "Design System: Cairn");
        assert_eq!(ste(md)["sentences"], 1);
    }

    #[test]
    fn ste_counts_prose_only() {
        let long = "mot ".repeat(26);
        let md = format!("# Un titre très long qui ne compte pas\n\nUne phrase courte. {long}fin.\n\n```\n{long}\n```\n\n1. Lance `ssh host 'ls /root'`.\n2. Lis docs/01-a.md. Puis ferme.\n");
        let s = ste(&md);
        assert_eq!(s["sentences"], 5, "{s}");
        assert_eq!(s["long_sentences"], 1);
        assert_eq!(s["paragraphs"], 3);
        assert_eq!(s["long_paragraphs"], 0);
        assert_eq!(ste(&"Un. ".repeat(7))["long_paragraphs"], 1);
    }

    #[test]
    fn search_ignores_case() {
        let r = repo("search");
        let cfg = Config { listen: String::new(), trusted_proxies: vec![], require_groups: vec![], plan_url: String::new(), ticket_keys: vec![], repos: vec![r] };
        let found = search(&cfg, "slog");
        assert_eq!(found["total"], 1);
        assert_eq!(found["docs"][0]["title"], "Stockage");
        assert_eq!(found["docs"][0]["hits"][0]["line"], 3);
        assert_eq!(search(&cfg, "s")["total"], 0);
        assert_eq!(search(&cfg, "absent")["total"], 0);
        fs::remove_dir_all(&cfg.repos[0].path).unwrap();
    }

    #[test]
    fn journals_and_retired_docs_are_archives() {
        assert!(archived("docs/13-atlas-journal.md", "13 — ATLAS : journal daté"));
        assert!(archived("docs/13-atlas.md", "13 — ATLAS : référentiel démonté (NetBox)"));
        assert!(archived("docs/33-shop-plane.md", "SHOP — Plane (Arrêté le 2026-11-22)"));
        assert!(!archived("docs/34-cairn-plan.md", "Cairn Plan — suivi de projets maison"));
        assert!(!archived("docs/journal.md", "Journal"));
    }

    #[test]
    fn query_is_decoded() {
        assert_eq!(param("repo=iac&path=docs%2F01-a.md", "path").unwrap(), "docs/01-a.md");
        assert_eq!(param("q=c%C3%A2ble+r%C3%A9seau", "q").unwrap(), "câble réseau");
        assert!(param("q=%zz", "q").is_none());
        assert_eq!(param("q=%4", "q").unwrap(), "%4");
        assert!(param("a=1", "q").is_none());
    }

    #[test]
    fn configuration_is_checked() {
        let cfg = config(&json!({ "trusted_proxies": ["127.0.0.1"], "plan_url": "https://plan.example.org/", "repos": [{ "name": "iac", "path": "/srv/iac" }] }));
        assert_eq!(cfg.plan_url, "https://plan.example.org");
        assert_eq!(cfg.repos[0].title, "iac");
        assert!(JS.contains(&MERMAID_PATH[1..]));
    }
}
