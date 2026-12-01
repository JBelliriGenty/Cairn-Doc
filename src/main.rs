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

const KEYS: [&str; 8] = ["listen", "trusted_proxies", "require_groups", "admin_groups", "plan_url", "ticket_keys", "repos", "summaries_dir"];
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
    /// Key of the Cairn Plan project of this repository: its docs show the tickets
    /// of that project only. Empty: the tickets of every project.
    project: String,
    /// Address of the editor of the forge, the path of a file goes after it
    /// (Forgejo: https://forge/org/repo/_edit/main/). Empty: no "Modifier" link.
    edit_url: String,
    /// Groups whose members read this repository, besides admin_groups.
    groups: Vec<String>,
}

struct Config {
    listen: String,
    trusted_proxies: Vec<String>,
    require_groups: Vec<String>,
    /// Groups that read every repository. Empty: everyone who gets in reads them all.
    admin_groups: Vec<String>,
    plan_url: String,
    ticket_keys: Vec<String>,
    repos: Vec<Repo>,
    /// Folder of <repo>.json written by summarize.py: one sentence per folder of code.
    summaries_dir: Option<PathBuf>,
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// The repositories this person reads: all of them for admin_groups (or when it is
/// empty), else those whose groups hold one of theirs.
fn readable<'a>(cfg: &'a Config, groups: &[String]) -> Vec<&'a Repo> {
    let has = |list: &[String]| groups.iter().any(|g| list.contains(g));
    let admin = cfg.admin_groups.is_empty() || has(&cfg.admin_groups);
    cfg.repos.iter().filter(|r| admin || has(&r.groups)).collect()
}

/// One plain http(s) address: it goes into the CSP (plan_url) or a link (edit_url).
fn plain_url(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://"))
        && !u.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, ';' | ',' | '\'' | '"' | '<' | '>'))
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
            let project = r["project"].as_str().unwrap_or("").to_string();
            assert!(project.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()), "repos[].project: a key of Cairn Plan (A-Z, 0-9): {project}");
            let edit_url = r["edit_url"].as_str().unwrap_or("").to_string();
            assert!(edit_url.is_empty() || plain_url(&edit_url), "repos[].edit_url: one http(s) address: {edit_url}");
            Repo { title: r["title"].as_str().unwrap_or(&name).to_string(), path: PathBuf::from(r["path"].as_str().expect("repos[].path")), name, project, edit_url, groups: strings(r, "groups") }
        })
        .collect();
    let cfg = Config {
        listen: v["listen"].as_str().unwrap_or("127.0.0.1:9096").to_string(),
        trusted_proxies: strings(v, "trusted_proxies"),
        require_groups: strings(v, "require_groups"),
        admin_groups: strings(v, "admin_groups"),
        plan_url: v["plan_url"].as_str().unwrap_or("").trim_end_matches('/').to_string(),
        ticket_keys: strings(v, "ticket_keys"),
        repos,
        summaries_dir: v["summaries_dir"].as_str().map(PathBuf::from),
    };
    assert!(!cfg.trusted_proxies.is_empty(), "trusted_proxies is empty: nobody could sign in");
    // plan_url goes into the CSP of the page (connect-src): one plain address, nothing more
    assert!(cfg.plan_url.is_empty() || plain_url(&cfg.plan_url), "plan_url: one http(s) address: {}", cfg.plan_url);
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

fn list(cfg: &Config, user: &str, repos: &[&Repo]) -> Value {
    let repos: Vec<Value> = repos
        .iter()
        .map(|r| {
            let docs: Vec<Value> = files(&r.path, &["md"])
                .into_iter()
                .map(|p| {
                    let t = fs::read(r.path.join(&p)).map(|b| title(&String::from_utf8_lossy(&b), &p)).unwrap_or_else(|_| p.clone());
                    json!({ "archived": archived(&p, &t), "path": p, "title": t })
                })
                .collect();
            json!({ "name": r.name, "title": r.title, "project": r.project, "edit_url": r.edit_url, "files": docs })
        })
        .collect();
    json!({ "user": user, "version": env!("CARGO_PKG_VERSION"), "plan_url": cfg.plan_url, "ticket_keys": cfg.ticket_keys, "repos": repos })
}

/// Lines that contain the words typed, whatever the case. ponytail: every file is
/// read at each search (about 3 MB today, a few ms); an index if the docs grow tenfold.
fn search(repos: &[&Repo], q: &str) -> Value {
    let q = q.trim().to_lowercase();
    let mut docs: Vec<Value> = Vec::new();
    let (mut total, mut more) = (0usize, false);
    if q.chars().count() < 2 {
        return json!({ "docs": docs, "total": 0, "more": false });
    }
    'all: for r in repos {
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

/// Files of code shown in the map. Links between files are found for rs, py, ts/js, Ansible yml and tf.
const CODE: [&str; 17] = ["rs", "py", "ts", "tsx", "js", "jsx", "mjs", "go", "sh", "sql", "tf", "yml", "yaml", "j2", "css", "html", "toml"];
/// A larger file is generated or minified: counted, not read for links.
const MAX_CODE_BYTES: usize = 512 * 1024;

/// A path with its "." and ".." resolved. None: it leaves the repository.
fn norm(p: &str) -> Option<String> {
    let mut out: Vec<&str> = Vec::new();
    for s in p.split('/') {
        match s {
            "" | "." => {}
            ".." => { out.pop()?; }
            s => out.push(s),
        }
    }
    Some(out.join("/"))
}

fn parent(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(d, _)| d)
}

fn join(dir: &str, rel: &str) -> Option<String> {
    norm(&if dir.is_empty() { rel.to_string() } else { format!("{dir}/{rel}") })
}

/// The folders from the folder of the file up to the root of the repository ("").
fn ancestors(path: &str) -> Vec<&str> {
    let mut out = vec![];
    let mut d = parent(path);
    loop {
        out.push(d);
        if d.is_empty() { return out; }
        d = parent(d);
    }
}

/// The quoted names after each marker: `from "x"`, `import("x")`, `require('x')`.
fn quoted_after<'a>(text: &'a str, markers: &[&str]) -> Vec<&'a str> {
    let mut out = vec![];
    for m in markers {
        for (at, _) in text.match_indices(m) {
            let rest = text[at + m.len()..].trim_start();
            let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'' | '`')) else { continue };
            if let Some(end) = rest[1..].find(q) {
                out.push(&rest[1..1 + end]);
            }
        }
    }
    out
}

/// Candidate files for each import of a file, most likely first. `marker` tells
/// whether a file exists at the root of a folder (tsconfig.json, Cargo.toml).
fn imports(path: &str, text: &str, marker: &dyn Fn(&str) -> bool) -> Vec<Vec<String>> {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let dir = parent(path);
    let mut out = vec![];
    match ext.as_str() {
        "ts" | "tsx" | "js" | "jsx" | "mjs" => {
            // ponytail: "@/" is read as <folder of tsconfig.json>/src/, the Next.js default; read compilerOptions.paths if a repo differs
            let ts_root = ancestors(path).into_iter().find(|d| marker(&join(d, "tsconfig.json").unwrap_or_default()));
            // comment lines left out: `// see Array.from("x")` is not an import
            let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//") && !l.trim_start().starts_with('*')).collect::<Vec<_>>().join("\n");
            for spec in quoted_after(&code, &["from", "import(", "require(", "import "]) {
                let base = if spec.starts_with("./") || spec.starts_with("../") {
                    join(dir, spec)
                } else if let (Some(rest), Some(root)) = (spec.strip_prefix("@/"), ts_root) {
                    join(root, &format!("src/{rest}"))
                } else {
                    None   // a package, not a file of the repository
                };
                if let Some(b) = base {
                    out.push(["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"].iter().map(|x| format!("{b}{x}")).collect());
                }
            }
        }
        "py" => {
            // one statement per line: comments cut, `from x import (` joined with its next lines up to ")"
            let mut stmts: Vec<String> = vec![];
            let mut open = false;
            for l in text.lines() {
                let l = l.split('#').next().unwrap_or("").trim();
                if open {
                    stmts.last_mut().unwrap().push_str(&format!(" {l}"));
                } else {
                    stmts.push(l.to_string());
                }
                let last = stmts.last().unwrap();
                open = last.starts_with("from ") && last.contains(" import (") && !last.contains(')');
            }
            for l in stmts.iter().map(String::as_str) {
                // (module, names imported from it): `from a.b import c, d` gives ("a.b", [c, d])
                let pairs: Vec<(&str, Vec<&str>)> = if let Some(r) = l.strip_prefix("from ") {
                    let (m, names) = r.split_once(" import ").unwrap_or((r, ""));
                    let names = names
                        .split(',')
                        .filter_map(|n| n.trim_matches(|c: char| c == '(' || c == ')' || c.is_whitespace()).split_whitespace().next())
                        .filter(|n| n.chars().all(|c| c.is_alphanumeric() || c == '_'))
                        .collect();
                    vec![(m.trim(), names)]
                } else if let Some(r) = l.strip_prefix("import ") {
                    r.split(',').filter_map(|m| m.split_whitespace().next()).map(|m| (m, vec![])).collect()
                } else {
                    continue;
                };
                for (m, names) in pairs {
                    let dots = m.len() - m.trim_start_matches('.').len();
                    let rel = m[dots..].replace('.', "/");
                    let roots: Vec<String> = if dots > 0 {
                        // from . import x / from ..a import b: relative to the package of the file
                        (1..dots).try_fold(dir.to_string(), |d, _| (!d.is_empty()).then(|| parent(&d).to_string())).into_iter().collect()
                    } else {
                        // nearest package root first; each folder and its src/ (the "src layout":
                        // tests/ beside src/ import the package that lives in src/)
                        ancestors(path).into_iter().flat_map(|d| [d.to_string(), join(d, "src").unwrap_or_default()]).collect()
                    };
                    // in one root: a module file, or a package (its __init__.py)
                    let at = |r: &str, rel: &str| -> Vec<String> {
                        if rel.is_empty() { return join(r, "__init__.py").into_iter().collect(); }
                        [format!("{rel}.py"), format!("{rel}/__init__.py")].iter().filter_map(|f| join(r, f)).collect()
                    };
                    // `from pkg import mod`: the submodule if there is one, else the package;
                    // the nearest root first, for the submodule and the package alike
                    for n in &names {
                        let sub = if rel.is_empty() { n.to_string() } else { format!("{rel}/{n}") };
                        out.push(roots.iter().flat_map(|r| at(r, &sub).into_iter().chain(at(r, &rel))).collect());
                    }
                    if names.is_empty() && !rel.is_empty() {
                        out.push(roots.iter().flat_map(|r| at(r, &rel)).collect());
                    }
                }
            }
        }
        "rs" => {
            let src = ancestors(path).into_iter().find(|d| marker(&join(d, "Cargo.toml").unwrap_or_default())).and_then(|d| join(d, "src"));
            // the folder of the submodules of this file: its own folder for main.rs, lib.rs and mod.rs
            let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".rs");
            let mods = if ["main", "lib", "mod"].contains(&stem) { dir.to_string() } else { join(dir, stem).unwrap_or_default() };
            for l in text.lines().map(str::trim_start) {
                let l = l.strip_prefix("pub ").unwrap_or(l);
                if let Some(name) = l.strip_prefix("mod ").and_then(|r| r.strip_suffix(';')) {
                    out.push([format!("{name}.rs"), format!("{name}/mod.rs")].iter().filter_map(|f| join(&mods, f)).collect());
                } else if let (Some(r), Some(src)) = (l.strip_prefix("use crate::"), &src) {
                    let segs: Vec<&str> = r.split("::").take_while(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_')).collect();
                    out.push((1..=segs.len()).rev().flat_map(|n| {
                        let p = segs[..n].join("/");
                        [format!("{p}.rs"), format!("{p}/mod.rs")].map(|f| join(src, &f).unwrap_or_default())
                    }).collect());
                }
            }
        }
        "yml" | "yaml" => {
            // Ansible, read line by line (no YAML parser): roles of a play or of meta
            // dependencies, include_role/import_role, import_playbook, include_tasks/import_tasks.
            // A name built with "{{ }}" is only known at run time: left out.
            let value = |s: &str| Some(s.split(" #").next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'').to_string()).filter(|v| !v.is_empty() && !v.contains("{{"));
            let role = |name: &str| -> Vec<String> {
                ancestors(path).into_iter().flat_map(|a| {
                    let roots = [join(a, "roles"), (a == "roles" || a.ends_with("/roles")).then(|| a.to_string())];
                    roots.into_iter().flatten().flat_map(|r| ["tasks/main.yml", "tasks/main.yaml", "meta/main.yml", "defaults/main.yml"].map(|f| join(&r, &format!("{name}/{f}")).unwrap_or_default()))
                }).collect()
            };
            let lines: Vec<(usize, &str)> = text.lines().map(|l| (l.len() - l.trim_start().len(), l.trim())).collect();
            let key = |l: &str, k: &str| -> Option<String> {
                let l = l.strip_prefix("- ").unwrap_or(l).trim_start();
                let l = l.strip_prefix("ansible.builtin.").unwrap_or(l);
                l.strip_prefix(k).and_then(|r| r.strip_prefix(':')).map(|r| r.trim().to_string())
            };
            let mut i = 0;
            while i < lines.len() {
                let (indent, l) = lines[i];
                i += 1;
                if key(l, "roles").or_else(|| key(l, "dependencies")).is_some_and(|r| r.is_empty() || r.starts_with('#')) {
                    // the list under the key: "- name", "- role: name", "- { role: name, ... }"
                    let mut item = None;
                    while i < lines.len() {
                        let (ind, l) = lines[i];
                        if l.is_empty() || l.starts_with('#') { i += 1; continue; }
                        let first = *item.get_or_insert(ind);
                        if ind < first || ind < indent || (ind == first && !l.starts_with("- ")) { break; }
                        i += 1;
                        if ind == first {
                            let it = l[2..].trim().trim_start_matches('{').trim();
                            let name = key(it, "role").or_else(|| key(it, "name")).unwrap_or_else(|| it.to_string());
                            if let Some(n) = value(name.split(',').next().unwrap_or("").trim_end_matches('}')) { out.push(role(&n)); }
                        }
                    }
                } else if key(l, "include_role").or_else(|| key(l, "import_role")).is_some() {
                    // name: on one of the next lines, deeper than the key
                    if let Some(n) = lines[i..].iter().take_while(|(ind, _)| *ind > indent).find_map(|(_, l)| key(l, "name")).and_then(|n| value(&n)) {
                        out.push(role(&n));
                    }
                } else if let Some(f) = key(l, "import_playbook").or_else(|| key(l, "include_tasks")).or_else(|| key(l, "import_tasks")).and_then(|f| value(&f)) {
                    out.push(join(dir, &f).into_iter().collect());
                }
            }
        }
        "tf" => {
            // Tofu: `source = "./modules/x"` of a module block; the folder is shown by its main.tf
            for l in text.lines().map(str::trim) {
                let Some(v) = l.strip_prefix("source").map(str::trim_start).and_then(|r| r.strip_prefix('=')) else { continue };
                let Some((v, _)) = v.trim().strip_prefix('"').and_then(|r| r.split_once('"')) else { continue };
                if v.starts_with("./") || v.starts_with("../") {
                    out.push(join(dir, &format!("{v}/main.tf")).into_iter().collect());
                }
            }
        }
        _ => {}
    }
    out
}

/// The map of the code of a repository: each file with its lines and the files it
/// uses. Built at each request from the clone. ponytail: every file is read again
/// (Blog: about 700 files, a few ms); a cache keyed on the commit if it gets slow.
fn code_map(repo: &Repo) -> Value {
    let paths = files(&repo.path, &CODE);
    let index: std::collections::HashMap<&str, usize> = paths.iter().enumerate().map(|(i, p)| (p.as_str(), i)).collect();
    let marker = |p: &str| fs::symlink_metadata(repo.path.join(p)).is_ok_and(|m| m.is_file());
    let out: Vec<Value> = paths
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let full = repo.path.join(p);
            let big = fs::metadata(&full).map_or(true, |m| m.len() as usize > MAX_CODE_BYTES);
            let bytes = if big { vec![] } else { fs::read(&full).unwrap_or_default() };
            let text = String::from_utf8_lossy(&bytes);
            let lines = text.lines().count();
            let mut deps: Vec<usize> = if big {
                vec![]
            } else {
                imports(p, &text, &marker).iter().filter_map(|c| c.iter().find_map(|f| index.get(f.as_str()).copied())).filter(|&d| d != i).collect()
            };
            deps.sort_unstable();
            deps.dedup();
            json!({ "path": p, "lines": lines, "deps": deps })
        })
        .collect();
    json!({ "files": out })
}

/// Words in a file name that say "secret": such a file is never shown, whatever it holds.
const SECRET_NAMES: [&str; 9] = ["secret", "sops", "password", "passwd", "credential", "token", "private", ".env", "id_rsa"];

/// The text of a file of the code map, to read it in the page. Refused: a path out
/// of the map (same guard as the docs), a file over 512 KiB, a name that says
/// "secret", a text that holds a private key or a SOPS-encrypted value.
fn code_text(repo: &Repo, path: &str) -> Result<String, &'static str> {
    let name = path.to_lowercase();
    if SECRET_NAMES.iter().any(|w| name.contains(w)) {
        return Err("secret");
    }
    if !files(&repo.path, &CODE).iter().any(|f| f == path) {
        return Err("no such file");
    }
    // the size first: a huge file is never loaded
    if fs::metadata(repo.path.join(path)).map_or(true, |m| m.len() as usize > MAX_CODE_BYTES) {
        return Err("too big");
    }
    let bytes = fs::read(repo.path.join(path)).map_err(|_| "no such file")?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // "PRIVATE KEY": PEM and OpenSSH keys, and PGP "PRIVATE KEY BLOCK"
    if text.contains("PRIVATE KEY") || text.contains("ENC[AES256_GCM") {
        return Err("secret");
    }
    Ok(text)
}

/// The sentence of each folder, from <summaries_dir>/<repo>.json. The name of a
/// repository is checked at start (letters, digits, - and _): no path from outside.
fn summaries(cfg: &Config, repo: &Repo) -> Value {
    let Some(dir) = &cfg.summaries_dir else { return json!({}) };
    let v: Value = fs::read(dir.join(format!("{}.json", repo.name))).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let out: serde_json::Map<String, Value> = v.as_object().into_iter().flatten()
        .filter_map(|(k, e)| e["text"].as_str().map(|t| (k.clone(), json!(t))))
        .collect();
    Value::Object(out)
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

/// Who is asking and their groups, as told by a trusted proxy. None: not allowed in.
fn user(cfg: &Config, r: &Request) -> Option<(String, Vec<String>)> {
    let ip = r.remote_addr()?.ip().to_string();
    if !cfg.trusted_proxies.contains(&ip) {
        return None;
    }
    let login = header(r, "Remote-User").to_lowercase();
    if login.is_empty() || login.len() > 64 || !login.chars().all(|c| c.is_ascii_alphanumeric() || "._-@".contains(c)) {
        return None;
    }
    let groups: Vec<String> = header(r, "Remote-Groups").split(',').map(|g| g.trim().to_string()).filter(|g| !g.is_empty()).collect();
    if !cfg.require_groups.is_empty() && !groups.iter().any(|g| cfg.require_groups.contains(g)) {
        return None;
    }
    Some((login, groups))
}

// The page alone gets `style-src 'unsafe-inline'`: Mermaid puts a <style> element and
// style attributes in each SVG it draws. `script-src` stays closed (`default-src 'self'`).
// With plan_url, the page may also read Cairn Plan (`connect-src`): the tickets of a doc.
fn csp(ctype: &str, plan_url: &str) -> String {
    if ctype == "text/html" {
        let plan = if plan_url.is_empty() { String::new() } else { format!("; connect-src 'self' {plan_url}") };
        format!("default-src 'self'; style-src 'self' 'unsafe-inline'{plan}; frame-ancestors 'none'")
    } else {
        "default-src 'self'; frame-ancestors 'none'".to_string()
    }
}

fn respond(r: Request, code: u16, body: Vec<u8>, ctype: &str, cache: &str) {
    respond_csp(r, code, body, ctype, cache, "")
}

fn respond_csp(r: Request, code: u16, body: Vec<u8>, ctype: &str, cache: &str, plan_url: &str) {
    let h = |k: &str, v: &str| Header::from_bytes(k, v).unwrap();
    let full = if ctype.starts_with("image/") && ctype != "image/svg+xml" { ctype.to_string() } else { format!("{ctype}; charset=utf-8") };
    let _ = r.respond(
        Response::from_data(body)
            .with_status_code(code)
            .with_header(h("Content-Type", &full))
            .with_header(h("Cache-Control", cache))
            .with_header(h("X-Content-Type-Options", "nosniff"))
            .with_header(h("Referrer-Policy", "no-referrer"))
            // the page compares it with the version that sent its script: a new one reloads it
            .with_header(h("X-Doc-Version", env!("CARGO_PKG_VERSION")))
            .with_header(h("Content-Security-Policy", &csp(ctype, plan_url))),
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
    let Some((login, groups)) = user(cfg, &r) else {
        return reply(r, 403, json!({ "error": "not signed in" }));
    };
    let mine = readable(cfg, &groups);
    let fixed = |r: Request, body: &str, ctype: &str| respond(r, 200, body.as_bytes().to_vec(), ctype, "no-cache");
    let repo = || param(&query, "repo").and_then(|n| mine.iter().copied().find(|r| r.name == n));
    let file = param(&query, "path").unwrap_or_default();
    match path.as_str() {
        "/" => respond_csp(r, 200, INDEX.as_bytes().to_vec(), "text/html", "no-cache", &cfg.plan_url),
        "/doc.js" => fixed(r, JS, "text/javascript"),
        "/doc.css" => fixed(r, CSS, "text/css"),
        "/icon.svg" => fixed(r, ICON, "image/svg+xml"),
        MERMAID_PATH => respond(r, 200, MERMAID.as_bytes().to_vec(), "text/javascript", "public, max-age=31536000, immutable"),
        "/api/docs" => reply(r, 200, list(cfg, &login, &mine)),
        "/api/search" => reply(r, 200, search(&mine, &param(&query, "q").unwrap_or_default())),
        "/api/doc" => match repo().and_then(|rp| text_of(rp, &file)) {
            Some(md) => {
                let t = title(&md, &file);
                reply(r, 200, json!({ "archived": archived(&file, &t), "title": t, "html": render(&md), "ste": ste(&md) }))
            }
            None => reply(r, 404, json!({ "error": "no such doc" })),
        },
        "/api/map" => match repo() {
            Some(rp) => {
                let mut m = code_map(rp);
                m["summaries"] = summaries(cfg, rp);
                reply(r, 200, m)
            }
            None => reply(r, 404, json!({ "error": "no such repository" })),
        },
        "/api/code" => match repo().map(|rp| code_text(rp, &file)) {
            Some(Ok(text)) => reply(r, 200, json!({ "path": file, "text": text })),
            Some(Err("no such file")) | None => reply(r, 404, json!({ "error": "no such file" })),
            Some(Err(why)) => reply(r, 403, json!({ "error": why })),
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
        Repo { name: "iac".into(), title: "iac".into(), path: root, project: String::new(), edit_url: String::new(), groups: vec![] }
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
    fn repositories_by_group() {
        let r = |name: &str, groups: &[&str]| Repo { name: name.into(), title: name.into(), path: PathBuf::new(), project: String::new(), edit_url: String::new(), groups: groups.iter().map(|g| g.to_string()).collect() };
        let mut cfg = Config { listen: String::new(), trusted_proxies: vec![], require_groups: vec![], admin_groups: vec!["admins".into()], plan_url: String::new(), ticket_keys: vec![], repos: vec![r("infra", &[]), r("app", &["app-readers"]), r("site", &["site-readers"])], summaries_dir: None };
        let names = |cfg: &Config, groups: &[&str]| readable(cfg, &groups.iter().map(|g| g.to_string()).collect::<Vec<_>>()).iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&cfg, &["admins"]), ["infra", "app", "site"]);
        assert_eq!(names(&cfg, &["app-readers", "other"]), ["app"]);
        assert!(names(&cfg, &["other"]).is_empty());
        assert!(names(&cfg, &[]).is_empty());
        cfg.admin_groups.clear();   // no admin_groups: as before 0.11.0, everyone reads everything
        assert_eq!(names(&cfg, &[]).len(), 3);
    }

    #[test]
    fn search_ignores_case() {
        let r = repo("search");
        let cfg = Config { listen: String::new(), trusted_proxies: vec![], require_groups: vec![], admin_groups: vec![], plan_url: String::new(), ticket_keys: vec![], repos: vec![r], summaries_dir: None };
        let all = readable(&cfg, &[]);
        let found = search(&all, "slog");
        assert_eq!(found["total"], 1);
        assert_eq!(found["docs"][0]["title"], "Stockage");
        assert_eq!(found["docs"][0]["hits"][0]["line"], 3);
        assert_eq!(search(&all, "s")["total"], 0);
        assert_eq!(search(&all, "absent")["total"], 0);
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
    fn code_map_links_files() {
        let root = std::env::temp_dir().join(format!("cairn-doc-test-{}-map", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |p: &str, s: &str| {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, s).unwrap();
        };
        put("web/tsconfig.json", "{}");
        put("web/src/app/page.tsx", "import { A } from \"@/lib/a\";\nimport x from './b';\nimport React from \"react\";\n");
        put("web/src/app/b.ts", "export const b = 1;\n");
        put("web/src/lib/a.ts", "const c = require(\"../../../../outside\");\n// Array.from(\"../app/b\")\n");
        put("back/src/pkg/__init__.py", "");
        put("back/src/pkg/models/enums.py", "X = 1\n");
        put("back/src/pkg/api.py", "from pkg.models.enums import X\nfrom . import y\nimport os, pkg.models\nfrom .models import enums\n");
        put("back/src/pkg/jobs.py", "from . import worker, nothing  # see api, models\nfrom pkg import (\n    api,  # the routes\n    models,\n)\n");
        put("back/src/pkg/core/__init__.py", "user = 1\n");
        put("back/src/core/user.py", "");
        put("back/src/pkg/views.py", "from core import user\n");
        put("back/src/pkg/worker.py", "");
        put("back/tests/test_api.py", "from pkg.api import run\nfrom pkg.models import enums\n");
        put("rs/Cargo.toml", "");
        put("rs/src/main.rs", "mod calc;\npub mod api;\nuse crate::calc::round_to;\n");
        put("rs/src/calc.rs", "");
        put("rs/src/api/mod.rs", "mod routes;\nuse crate::calc::{a, b};\n");
        put("rs/src/api/routes.rs", "use crate::api::Thing;\n");
        let r = Repo { name: "t".into(), title: "t".into(), path: root.clone(), project: String::new(), edit_url: String::new(), groups: vec![] };
        let m = code_map(&r);
        let files = m["files"].as_array().unwrap();
        let deps = |p: &str| -> Vec<String> {
            let f = files.iter().find(|f| f["path"] == p).unwrap_or_else(|| panic!("{p}"));
            f["deps"].as_array().unwrap().iter().map(|i| files[i.as_u64().unwrap() as usize]["path"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(deps("web/src/app/page.tsx"), ["web/src/app/b.ts", "web/src/lib/a.ts"]);
        assert!(deps("web/src/lib/a.ts").is_empty());
        // `from . import y`: y is no file, so the package (__init__.py)
        assert_eq!(deps("back/src/pkg/api.py"), ["back/src/pkg/__init__.py", "back/src/pkg/models/enums.py"]);
        // a submodule by its name, also in a multi-line import; a comment is no name
        assert_eq!(deps("back/src/pkg/jobs.py"), ["back/src/pkg/__init__.py", "back/src/pkg/api.py", "back/src/pkg/worker.py"]);
        // the nearest root wins: pkg/core (a package that defines user), not core/user.py higher up
        assert_eq!(deps("back/src/pkg/views.py"), ["back/src/pkg/core/__init__.py"]);
        // tests/ beside src/: the package found in src/
        assert_eq!(deps("back/tests/test_api.py"), ["back/src/pkg/api.py", "back/src/pkg/models/enums.py"]);
        assert_eq!(deps("rs/src/main.rs"), ["rs/src/api/mod.rs", "rs/src/calc.rs"]);
        assert_eq!(deps("rs/src/api/mod.rs"), ["rs/src/api/routes.rs", "rs/src/calc.rs"]);
        assert_eq!(deps("rs/src/api/routes.rs"), ["rs/src/api/mod.rs"]);
        assert_eq!(files.iter().find(|f| f["path"] == "rs/src/main.rs").unwrap()["lines"], 3);
        assert!(files.iter().all(|f| f["path"] != "web/tsconfig.json"));
        assert_eq!(norm("a/../../b"), None);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn code_text_refuses_secrets() {
        let root = std::env::temp_dir().join(format!("cairn-doc-test-{}-code", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |p: &str, s: &str| {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, s).unwrap();
        };
        put("src/main.rs", "fn main() {}\n");
        put("group_vars/all/secrets.sops.yml", "a: 1\n");
        put("deploy/key.sh", "cat <<EOF\n-----BEGIN OPENSSH PRIVATE KEY-----\nEOF\n");   // pragma: allowlist secret
        put("deploy/pgp.sh", "-----BEGIN PGP PRIVATE KEY BLOCK-----\n");   // pragma: allowlist secret
        put("deploy/vars.yml", "pw: ENC[AES256_GCM,data:x]\n");   // pragma: allowlist secret
        put("notes.md", "# notes\n");
        put("big.py", &"x = 1\n".repeat(MAX_CODE_BYTES / 6 + 10));
        let r = Repo { name: "t".into(), title: "t".into(), path: root.clone(), project: String::new(), edit_url: String::new(), groups: vec![] };
        assert_eq!(code_text(&r, "src/main.rs").as_deref(), Ok("fn main() {}\n"));
        assert_eq!(code_text(&r, "group_vars/all/secrets.sops.yml"), Err("secret"));
        assert_eq!(code_text(&r, "deploy/key.sh"), Err("secret"));
        assert_eq!(code_text(&r, "deploy/vars.yml"), Err("secret"));
        assert_eq!(code_text(&r, "deploy/pgp.sh"), Err("secret"));
        assert_eq!(code_text(&r, "notes.md"), Err("no such file"));   // not a file of the map
        assert_eq!(code_text(&r, "../etc/passwd"), Err("secret"));
        assert_eq!(code_text(&r, "../etc/hosts"), Err("no such file"));
        assert_eq!(code_text(&r, "big.py"), Err("too big"));
        assert!(plain_url("https://forge.example.org/o/r/_edit/main/"));
        assert!(!plain_url("javascript:alert(1)"));
        assert!(!plain_url("https://x\" onmouseover=\"y"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn code_map_links_ansible_and_tofu() {
        let root = std::env::temp_dir().join(format!("cairn-doc-test-{}-ansible", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let put = |p: &str, s: &str| {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, s).unwrap();
        };
        put("ansible/playbooks/site.yml", "- name: DNS
  import_playbook: dns.yml

- name: Docker
  hosts: all
  roles:
    - docker
    # a comment
    - role: ntfy
      vars: { a: 1 }
    - { role: kuma, tags: k }
  tasks:
    - name: More
      ansible.builtin.include_tasks: tasks/more.yml
    - name: Dynamic
      ansible.builtin.include_role:
        name: \"{{ which }}\"
    - name: Static
      ansible.builtin.include_role:
        name: ntfy
");
        put("ansible/playbooks/dns.yml", "- hosts: all
  roles: # the base
  - docker # with dockge
  tasks: []
");
        put("ansible/playbooks/tasks/more.yml", "- debug: {}
");
        put("ansible/roles/docker/tasks/main.yml", "- import_tasks: dockge.yml
");
        put("ansible/roles/docker/tasks/dockge.yml", "");
        put("ansible/roles/ntfy/tasks/main.yml", "");
        put("ansible/roles/kuma/defaults/main.yml", "");
        put("ansible/roles/kuma/meta/main.yml", "dependencies:
  - role: docker
");
        put("tofu/main.tf", "module \"fw\" {
  source = \"./modules/fw\" # firewall
}
resource \"x\" \"y\" {
  source = \"0.0.0.0/0\"
}
");
        put("tofu/modules/fw/main.tf", "");
        let r = Repo { name: "t".into(), title: "t".into(), path: root.clone(), project: String::new(), edit_url: String::new(), groups: vec![] };
        let m = code_map(&r);
        let files = m["files"].as_array().unwrap();
        let deps = |p: &str| -> Vec<String> {
            let f = files.iter().find(|f| f["path"] == p).unwrap_or_else(|| panic!("{p}"));
            f["deps"].as_array().unwrap().iter().map(|i| files[i.as_u64().unwrap() as usize]["path"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(deps("ansible/playbooks/site.yml"), ["ansible/playbooks/dns.yml", "ansible/playbooks/tasks/more.yml", "ansible/roles/docker/tasks/main.yml", "ansible/roles/kuma/meta/main.yml", "ansible/roles/ntfy/tasks/main.yml"]);
        assert_eq!(deps("ansible/playbooks/dns.yml"), ["ansible/roles/docker/tasks/main.yml"]);
        assert_eq!(deps("ansible/roles/docker/tasks/main.yml"), ["ansible/roles/docker/tasks/dockge.yml"]);
        assert_eq!(deps("ansible/roles/kuma/meta/main.yml"), ["ansible/roles/docker/tasks/main.yml"]);
        assert_eq!(deps("tofu/main.tf"), ["tofu/modules/fw/main.tf"]);
        fs::remove_dir_all(&root).unwrap();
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
        assert_eq!(cfg.repos[0].project, "");
        assert!(csp("text/html", &cfg.plan_url).contains("connect-src 'self' https://plan.example.org;"));
        assert!(!csp("text/html", "").contains("connect-src") && !csp("text/javascript", &cfg.plan_url).contains("connect-src"));
        let with = config(&json!({ "trusted_proxies": ["127.0.0.1"], "repos": [{ "name": "shop", "path": "/srv/shop", "project": "SHOP" }] }));
        assert_eq!(with.repos[0].project, "SHOP");
        assert!(std::panic::catch_unwind(|| config(&json!({ "trusted_proxies": ["127.0.0.1"], "plan_url": "https://p.example.org; script-src *", "repos": [{ "name": "a", "path": "/a" }] }))).is_err());
        assert!(std::panic::catch_unwind(|| config(&json!({ "trusted_proxies": ["127.0.0.1"], "repos": [{ "name": "a", "path": "/a", "project": "x;y" }] }))).is_err());
        assert!(cfg.summaries_dir.is_none() && summaries(&cfg, &cfg.repos[0]) == json!({}));
        let dir = std::env::temp_dir().join(format!("cairn-doc-test-{}-sum", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("iac.json"), r#"{"tofu": {"tree": "ab", "text": "Décrit les invités."}, "x": {"tree": "cd"}}"#).unwrap();
        let cfg = config(&json!({ "trusted_proxies": ["127.0.0.1"], "summaries_dir": dir.to_str().unwrap(), "repos": [{ "name": "iac", "path": "/srv/iac" }] }));
        assert_eq!(summaries(&cfg, &cfg.repos[0]), json!({ "tofu": "Décrit les invités." }));
        fs::remove_dir_all(&dir).unwrap();
        assert!(JS.contains(&MERMAID_PATH[1..]));
    }
}
