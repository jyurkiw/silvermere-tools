//! The installed script packs as files, for the page's Packs tab: each pack's `README.md`
//! made into HTML, and its `pack.toml`, which the page may change.
//!
//! Everything is read from the server's scripts folder when it's asked for, not from the
//! website database: a pack that stops the others from running is still listed, says what's
//! wrong with it and can be put right.
//!
//! **A README is somebody else's text.** Its own HTML is shown as text, a link goes only to a
//! web or mail address, and no picture is fetched ([`html`]).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};
use serde_json::{Value as Json, json};
use silvermere_script::pack::{MANIFEST, PACKS_DIR};
use silvermere_script::{API_VERSION, Manifest, read_packs};

use crate::settings::{like, replace};
use crate::{Error, Result};

/// The longest file read: a README or manifest is a few pages.
const MOST: u64 = 1 << 20;

/// One save at a time, so that none goes over another.
static SAVING: Mutex<()> = Mutex::new(());

/// The pack folders of the scripts folder `dir`, by name. As the server reads them: folders
/// only, without the ones whose name starts with a dot.
fn folders(dir: &Path) -> Result<Vec<String>> {
    let root = dir.join(PACKS_DIR);
    let entries = match std::fs::read_dir(&root) {
        Ok(e) => e,
        // no packs folder is no packs, but the scripts folder itself must be there
        Err(_) if dir.is_dir() && !root.exists() => return Ok(Vec::new()),
        Err(e) => return Err(io(&root, &e)),
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.'))
        .collect();
    out.sort();
    Ok(out)
}

/// How many packs are installed; none when the folder can't be read.
pub fn count(dir: &Path) -> usize {
    folders(dir).map_or(0, |f| f.len())
}

/// The folder of pack `name`. Only a name the packs folder lists is one, so no name leads
/// out of it.
fn folder(dir: &Path, name: &str) -> Result<PathBuf> {
    if !folders(dir)?.iter().any(|f| f == name) {
        return Err(Error::NotFound(format!("no pack {name}")));
    }
    Ok(dir.join(PACKS_DIR).join(name))
}

fn io(path: &Path, e: &std::io::Error) -> Error {
    Error::Config(format!("{}: {e}", path.display()))
}

/// The bytes of the file `path`; `None` when there's none. A link is refused: a pack may hold
/// one that leads out of its folder.
fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let about = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(path, &e)),
    };
    let refuse = |why| Err(Error::Invalid(format!("{} {why}", path.display())));
    if !about.is_file() {
        return refuse("isn't a plain file");
    }
    if about.len() > MOST {
        return refuse("is over 1 MB, too long to show");
    }
    std::fs::read(path).map(Some).map_err(|e| io(path, &e))
}

/// A pack's `pack.toml`, if it has one.
fn manifest(folder: &Path) -> Result<Option<String>> {
    let path = folder.join(MANIFEST);
    read(&path)?
        .map(|b| {
            String::from_utf8(b)
                .map_err(|_| Error::Invalid(format!("{} isn't UTF-8 text", path.display())))
        })
        .transpose()
}

/// A pack's README and its file name, whatever the case it's written in.
fn readme(folder: &Path) -> Result<Option<(String, String)>> {
    let entries = std::fs::read_dir(folder).map_err(|e| io(folder, &e))?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.eq_ignore_ascii_case("readme.md"))
        .collect();
    names.sort();
    let Some(name) = names.into_iter().next() else {
        return Ok(None);
    };
    let text = read(&folder.join(&name))?.unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    let text = text.trim_start_matches('\u{feff}').to_string();
    Ok((!text.trim().is_empty()).then_some((name, text)))
}

/// Reads a `pack.toml`'s text as pack `name`'s, or says why the server wouldn't.
fn parse(name: &str, text: &str) -> std::result::Result<Manifest, String> {
    // TOML that can't be read at all: say where
    if let Err(e) = toml::from_str::<toml::Table>(text) {
        let line = e
            .span()
            .and_then(|s| text.get(..s.start))
            .map(|before| format!("line {}: ", before.matches('\n').count() + 1));
        return Err(format!("{}{}", line.unwrap_or_default(), e.message()));
    }
    let m = Manifest::parse(text)?;
    if m.name != name {
        return Err(format!(
            "name = \"{}\", but the pack's folder is `{name}`: they must be the same",
            m.name
        ));
    }
    Ok(m)
}

/// What's wrong with pack `name` by itself, and its manifest if it can be read.
fn look(folder: &Path, name: &str) -> (Option<Manifest>, Option<String>) {
    match manifest(folder) {
        Ok(None) => (None, Some(format!("no {MANIFEST}"))),
        Err(e) => (None, Some(e.to_string())),
        Ok(Some(text)) => match parse(name, &text) {
            Err(why) => (None, Some(format!("{MANIFEST}: {why}"))),
            Ok(m) if !m.requires.allows(API_VERSION) => {
                let why = format!("needs script API {}, not {API_VERSION}", m.requires);
                (Some(m), Some(why))
            }
            Ok(m) => (Some(m), None),
        },
    }
}

/// `GET /api/packs`: the installed packs, by name.
pub fn list(dir: &Path) -> Result<Json> {
    Ok(folders(dir)?
        .iter()
        .map(|name| {
            let at = dir.join(PACKS_DIR).join(name);
            let (m, problem) = look(&at, name);
            json!({
                "id": name,
                "name": name,
                "version": m.as_ref().map(|m| &m.version),
                "description": m.as_ref().map(|m| &m.description),
                "readme": readme(&at).is_ok_and(|r| r.is_some()),
                "problem": problem,
            })
        })
        .collect())
}

/// `GET /api/packs/{name}`: a pack's manifest, as text and as read, and its README as HTML.
pub fn pack(dir: &Path, name: &str) -> Result<Json> {
    let at = folder(dir, name)?;
    let (m, problem) = look(&at, name);
    let all = folders(dir)?;
    let (shown, no_readme) = match readme(&at) {
        Ok(r) => (r, None),
        Err(e) => (None, Some(e.to_string())),
    };
    Ok(json!({
        "id": name,
        "name": name,
        "problem": problem,
        "about": m.map(|m| json!({
            "version": m.version,
            "description": m.description,
            "requires": m.requires.to_string(),
            "origin": m.origin,
            "depends": m.depends.iter().map(|d| json!({
                "name": d.name(),
                "source": d.source(),
                "installed": all.iter().any(|f| f == d.name()),
            })).collect::<Vec<_>>(),
        })),
        "readme": shown.map(|(file, text)| json!({"file": file, "html": html(&text)})),
        "readme_error": no_readme,
        "manifest": {
            "path": at.join(MANIFEST).display().to_string(),
            "text": manifest(&at).ok().flatten(),
        },
    }))
}

/// Writes pack `name`'s `pack.toml` if it still is `was`, the text the form was filled from.
/// A text the server couldn't read as this pack's is refused. What was done, and what would
/// still stop the server's scripts from starting.
pub fn save(dir: &Path, name: &str, was: &str, now: &str) -> Result<Json> {
    let _one_at_a_time = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let at = folder(dir, name)?;
    let path = at.join(MANIFEST);
    let text = manifest(&at)?.ok_or_else(|| {
        Error::NotFound(format!(
            "{} isn't there, so it can't be changed",
            path.display()
        ))
    })?;
    if text != was {
        return Err(Error::Changed(format!(
            "{} has changed since this form was filled, so nothing was saved: read the file again",
            path.display()
        )));
    }
    if now.len() as u64 > MOST {
        return Err(Error::Invalid("nothing was saved: it's over 1 MB".into()));
    }
    let new = like(&text, now.to_string());
    parse(name, &new).map_err(|why| Error::Invalid(format!("nothing was saved: {why}")))?;
    if new != text {
        replace(&path, &new)?;
    }
    Ok(json!({
        "done": format!("Saved to {}.", path.display()),
        "warnings": read_packs(dir).err().unwrap_or_default(),
    }))
}

/// A README as HTML that's safe on the page: the tags are only the ones Markdown makes. HTML
/// in the text is shown as it's written (a comment is left out), a link that isn't to a web or
/// mail address is its words alone, and a picture is its description. Headings go down two
/// levels, below the page's own.
pub fn html(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    // whether each link open now is one that's kept
    let mut links = Vec::new();
    // the HTML block being read
    let mut block: Option<String> = None;
    let comment = |t: &str| {
        let t = t.trim();
        t.starts_with("<!--") && t.ends_with("-->")
    };
    let events = Parser::new_ext(text, options).flat_map(|e| -> Vec<Event<'_>> {
        match e {
            Event::Start(Tag::HtmlBlock) => {
                block = Some(String::new());
                vec![]
            }
            Event::Html(t) => match &mut block {
                Some(b) => {
                    b.push_str(&t);
                    vec![]
                }
                None => vec![Event::Text(t)],
            },
            Event::End(TagEnd::HtmlBlock) => match block.take() {
                Some(b) if !comment(&b) => vec![
                    Event::Start(Tag::Paragraph),
                    Event::Text(b.trim_end().to_string().into()),
                    Event::End(TagEnd::Paragraph),
                ],
                _ => vec![],
            },
            Event::InlineHtml(t) if comment(&t) => vec![],
            Event::InlineHtml(t) => vec![Event::Text(t)],
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                // an <address> in angle brackets is a mail address with no mailto: of its own
                let keep = web(&dest_url) || link_type == pulldown_cmark::LinkType::Email;
                links.push(keep);
                if keep {
                    vec![Event::Start(Tag::Link {
                        link_type,
                        dest_url,
                        title,
                        id,
                    })]
                } else {
                    vec![]
                }
            }
            Event::End(TagEnd::Link) => match links.pop() {
                Some(true) => vec![Event::End(TagEnd::Link)],
                _ => vec![],
            },
            Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => vec![],
            Event::Start(Tag::Heading { level, .. }) => vec![Event::Start(Tag::Heading {
                level: down(level),
                id: None,
                classes: vec![],
                attrs: vec![],
            })],
            Event::End(TagEnd::Heading(level)) => vec![Event::End(TagEnd::Heading(down(level)))],
            // its jumps would be taken for the page's own routes
            Event::FootnoteReference(n) => vec![Event::Text(CowStr::from(format!("[{n}]")))],
            Event::Start(Tag::FootnoteDefinition(n)) => {
                vec![Event::Text(CowStr::from(format!("[{n}] ")))]
            }
            Event::End(TagEnd::FootnoteDefinition) => vec![],
            e => vec![e],
        }
    });
    let mut out = String::new();
    pulldown_cmark::html::push_html(&mut out, events);
    out
}

/// Whether an address is one a README may link to.
fn web(to: &str) -> bool {
    let to = to.to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| to.starts_with(s))
}

fn down(level: pulldown_cmark::HeadingLevel) -> pulldown_cmark::HeadingLevel {
    use pulldown_cmark::HeadingLevel::{H3, H4, H5, H6};
    match level as usize {
        1 => H3,
        2 => H4,
        3 => H5,
        _ => H6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_is_rendered() {
        let h = html(
            "# Forge\n\nMakes *keys*.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```lua\nlocal x = 1 < 2\n```\n",
        );
        for part in [
            "<h3>Forge</h3>",
            "<em>keys</em>",
            "<td>1</td>",
            "<code class=\"language-lua\">local x = 1 &lt; 2",
        ] {
            assert!(h.contains(part), "{part} in {h}");
        }
    }

    #[test]
    fn a_readmes_own_html_is_only_text() {
        for bad in [
            "<script>alert(1)</script>",
            "<img src=x onerror=alert(1)>",
            "hello <img src=x onerror=alert(1)> there",
            "<div>\n\n<svg onload=alert(1)>\n\n</div>",
            "```\"><script>alert(1)</script>\nx\n```",
            "[^<script>]\n\n[^<script>]: <script>",
            "# x {#a onclick=alert(1)}",
            "<!-- a --> <script>alert(1)</script>",
            "<!-- a -->\n<script>alert(1)</script>\n<!-- b -->",
        ] {
            let h = html(bad);
            for tag in ["<script", "<img", "<svg", "<div"] {
                assert!(!h.contains(tag), "{bad:?} gives {h}");
            }
        }
        assert_eq!(html("<!-- a note\nof two lines -->\n").trim(), "");
        assert!(html("<b>x</b>").contains("&lt;b&gt;x&lt;/b&gt;"));
    }

    #[test]
    fn links_go_to_web_and_mail_addresses_only() {
        let h = html("[site](https://example.com/a?b=1) and <me@example.com>");
        assert!(
            h.contains("<a href=\"https://example.com/a?b=1\">site</a>"),
            "{h}"
        );
        assert!(h.contains("href=\"mailto:me@example.com\""), "{h}");
        for to in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "data:text/html,x",
            "../../book/packs.md",
            "#builders",
            "//example.com",
        ] {
            let h = html(&format!("[*words*]({to})"));
            assert_eq!(h.trim(), "<p><em>words</em></p>", "{to}");
        }
        // a badge: a picture in a link
        let h = html("[![build](https://example.com/b.svg)](https://example.com/ci)");
        assert_eq!(
            h.trim(),
            "<p><a href=\"https://example.com/ci\">build</a></p>"
        );
    }
}
