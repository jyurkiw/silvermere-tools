//! Changing smt's own configuration file (`smt.toml`), for the page's Settings tab.
//!
//! Only the settings that change are written ([`toml_edit`]): the comments, the order and
//! everything else in the file stay. The new text must read as a configuration
//! ([`config::parse`] and [`config::apply`]) before it takes the file's place.
//!
//! **The PostgreSQL password is written but never given out**: the form says only whether
//! there is one, and no error quotes the file or what was typed.

use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use clap::Parser;
use serde_json::{Value as Json, json};
use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::cli::{Cli, Command};
use crate::config::{self, Config};
use crate::{Error, Result};

/// What a setting holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `sqlite` or `postgres`.
    Backend,
    Text,
    /// An address and port to listen on.
    Listen,
    Port,
    /// A number of seconds.
    Seconds,
    /// Written, never shown.
    Secret,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Backend => "backend",
            Kind::Text => "text",
            Kind::Listen => "listen",
            Kind::Port => "port",
            Kind::Seconds => "seconds",
            Kind::Secret => "secret",
        }
    }
}

/// One setting of the file.
#[derive(Debug)]
pub struct Setting {
    /// Its table; empty for the top of the file.
    pub table: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    label: &'static str,
    about: &'static str,
    /// What it is when the file doesn't have it, in words.
    default: &'static str,
    /// The command line's option that overrides it.
    option: &'static str,
}

impl Setting {
    /// `table.name`, or `name` at the top of the file.
    pub fn key(&self) -> String {
        if self.table.is_empty() {
            self.name.into()
        } else {
            format!("{}.{}", self.table, self.name)
        }
    }

    fn invalid(&self, why: &str) -> Error {
        Error::Invalid(format!("{}: {why}", self.label))
    }
}

/// Every setting [`config::File`] reads, in the form's order.
pub const SETTINGS: &[Setting] = &[
    Setting {
        table: "",
        name: "database",
        kind: Kind::Backend,
        label: "Database",
        about: "Which of the two databases below smt uses.",
        default: "the one that has a table in the file; with both, it must be set",
        option: "--sl or --pg",
    },
    Setting {
        table: "sqlite",
        name: "path",
        kind: Kind::Text,
        label: "File",
        about: "The game's SQLite file. It must exist already: smt never makes one.",
        default: "none",
        option: "",
    },
    Setting {
        table: "postgres",
        name: "host",
        kind: Kind::Text,
        label: "Host",
        about: "The machine the PostgreSQL server runs on.",
        default: "localhost",
        option: "",
    },
    Setting {
        table: "postgres",
        name: "port",
        kind: Kind::Port,
        label: "Port",
        about: "The port it listens on.",
        default: "5432",
        option: "",
    },
    Setting {
        table: "postgres",
        name: "database",
        kind: Kind::Text,
        label: "Database name",
        about: "The game's database on that server.",
        default: "silvermere",
        option: "",
    },
    Setting {
        table: "postgres",
        name: "user",
        kind: Kind::Text,
        label: "User",
        about: "The user to sign in as.",
        default: "none",
        option: "-u",
    },
    Setting {
        table: "postgres",
        name: "password",
        kind: Kind::Secret,
        label: "Password",
        about: "That user's password. It's kept in the file as plain text and never shown here.",
        default: "none",
        option: "-p",
    },
    Setting {
        table: "web",
        name: "listen",
        kind: Kind::Listen,
        label: "Listen on",
        about: "The address and port of this page.",
        default: "127.0.0.1:8470",
        option: "--listen",
    },
    Setting {
        table: "web",
        name: "mudplay_set",
        kind: Kind::Text,
        label: "MudPlay set",
        about: "The folder smt mudplay-set wrote, which the Rooms tab reads.",
        default: "none: the rooms come from the database",
        option: "--mudplay-set",
    },
    Setting {
        table: "web",
        name: "reload",
        kind: Kind::Seconds,
        label: "Reload every",
        about: "Read the world again after this many seconds. 0 is never.",
        default: "never: only the Reload button",
        option: "--reload",
    },
    Setting {
        table: "web",
        name: "assets",
        kind: Kind::Text,
        label: "Assets folder",
        about: "The game server's assets folder. Its WCCMMHLP.MSG has the help.",
        default: "none: no help",
        option: "--assets",
    },
    Setting {
        table: "web",
        name: "scripts",
        kind: Kind::Text,
        label: "Scripts folder",
        about: "The game server's scripts folder, with packs and ids.lock.",
        default: "none: the world is shown without its packs",
        option: "--scripts",
    },
    Setting {
        table: "web",
        name: "database",
        kind: Kind::Text,
        label: "Website database (SQLite)",
        about: "The file this page's own copy of the world is built in. Every build replaces \
                it, so don't name a file you want to keep.",
        default: "<name>.web.db beside the game's file",
        option: "",
    },
    Setting {
        table: "web",
        name: "schema",
        kind: Kind::Text,
        label: "Website schema (PostgreSQL)",
        about: "The schema this page's own copy of the world is built in. Every build replaces \
                it, so don't name a schema you want to keep.",
        default: "web",
        option: "",
    },
];

/// The configuration file of this run, and the options that were given over it.
#[derive(Debug, Clone)]
pub struct Settings {
    path: PathBuf,
    /// The options as [`Setting::option`] has them, never their values.
    given: Vec<&'static str>,
    pg: bool,
    /// `--db`, as [`config::stand_in`] has it: never the address itself.
    db: Option<String>,
    /// Makes [`Settings::version`] a number that says nothing about the file outside this
    /// process: a plain hash could be used to try out passwords.
    salt: RandomState,
}

/// One save at a time.
static SAVING: Mutex<()> = Mutex::new(());

impl Settings {
    /// The file at `path` (as [`config::find`] picked it), under the command line `cli`.
    pub fn new(path: &Path, cli: &Cli) -> Result<Self> {
        let path = std::path::absolute(path).map_err(|e| io(path, &e))?;
        let mut given = Vec::new();
        let mut note = |yes: bool, option| {
            if yes {
                given.push(option);
            }
        };
        note(cli.pg || cli.sl, "--sl or --pg");
        note(cli.user.is_some(), "-u");
        note(cli.password.is_some(), "-p");
        if let Command::Serve(a) = &cli.command {
            note(a.listen.is_some(), "--listen");
            note(a.in_container, "--in-container");
            note(a.mudplay_set.is_some(), "--mudplay-set");
            note(a.reload.is_some(), "--reload");
            note(a.assets.is_some(), "--assets");
            note(a.scripts.is_some(), "--scripts");
        }
        Ok(Settings {
            path,
            given,
            pg: cli.pg,
            db: cli.db.as_deref().map(config::stand_in),
            salt: RandomState::new(),
        })
    }

    /// What the form is filled from: the file's path and version, and each setting with its
    /// value (for the password, only whether there is one).
    pub fn form(&self) -> Result<Json> {
        self.form_of(&self.read()?)
    }

    fn read(&self) -> Result<String> {
        std::fs::read_to_string(&self.path).map_err(|e| io(&self.path, &e))
    }

    fn version(&self, text: &str) -> String {
        format!("{:016x}", self.salt.hash_one(text))
    }

    fn form_of(&self, text: &str) -> Result<Json> {
        let doc = document(text)
            .map_err(|e| Error::Config(format!("{} can't be read: {e}", self.path.display())))?;
        let settings: Vec<Json> = SETTINGS
            .iter()
            .map(|s| {
                let item = item(&doc, s);
                let value = match s.kind {
                    Kind::Secret => Json::Null,
                    _ => item.map_or(Json::Null, |i| {
                        i.as_integer().map_or_else(|| json!(i.as_str()), Json::from)
                    }),
                };
                json!({
                    "key": s.key(),
                    "table": s.table,
                    "name": s.name,
                    "kind": s.kind.name(),
                    "label": s.label,
                    "about": s.about,
                    "default": s.default,
                    "set": item.is_some(),
                    "value": value,
                    "given": self.given(s),
                })
            })
            .collect();
        Ok(json!({
            "path": self.path.display().to_string(),
            "version": self.version(text),
            "settings": settings,
        }))
    }

    /// The option this run was given over the setting.
    fn given(&self, s: &Setting) -> Option<&'static str> {
        if let Some(db) = &self.db {
            let postgres = db.starts_with("postgres:");
            let over = match (s.table, s.name) {
                ("", _) => true,
                ("sqlite", _) => !postgres,
                // with nobody in the address, they're still the file's
                ("postgres", "user" | "password") => {
                    db.contains('@') && !self.given.contains(&s.option)
                }
                ("postgres", _) => postgres,
                _ => false,
            };
            if over {
                return Some("--db");
            }
        }
        let option = self.given.iter().find(|&&o| o == s.option)?;
        Some(match (s.kind, self.pg) {
            (Kind::Backend, true) => "--pg",
            (Kind::Backend, false) => "--sl",
            _ => option,
        })
    }

    /// Writes `changes` (a setting's key to its new value, null to take it out of the file)
    /// if the file still is the `version` the form was filled from. What was done, what the
    /// next start will stumble over, and the form as it is now.
    pub fn save(&self, version: &str, changes: &BTreeMap<String, Json>) -> Result<Json> {
        let _one_at_a_time = SAVING.lock().unwrap_or_else(|e| e.into_inner());
        let text = self.read()?;
        if self.version(&text) != version {
            return Err(Error::Changed(format!(
                "{} has changed since this form was filled, so nothing was saved: read the file \
                 again",
                self.path.display()
            )));
        }
        let mut doc = document(&text).map_err(|e| {
            Error::Config(format!(
                "{} can't be read, so nothing was saved: {e}",
                self.path.display()
            ))
        })?;
        if let Some(k) = changes
            .keys()
            .find(|k| !SETTINGS.iter().any(|s| s.key() == **k))
        {
            return Err(Error::Invalid(format!("no setting {k}")));
        }
        // in the file's order, so that new keys are too
        for s in SETTINGS {
            if let Some(v) = changes.get(&s.key()) {
                if v.is_null() {
                    remove(&mut doc, s);
                } else {
                    set(&mut doc, s, value(s, v)?);
                }
            }
        }
        // picked with nothing but its defaults, it still needs its table
        if item(&doc, &SETTINGS[0]).and_then(Item::as_str) == Some("postgres") {
            table(&mut doc, "postgres");
        }
        let new = like(&text, doc.to_string());
        let warnings = self.check(&new)?;
        if new != text {
            replace(&self.path, &new)?;
        }
        Ok(json!({
            "done": format!("Saved to {}.", self.path.display()),
            "warnings": warnings,
            "form": self.form_of(&new)?,
        }))
    }

    /// Refuses a text smt couldn't read as its configuration, and says what will keep
    /// `smt serve --edit` from starting with it and the options this run was given.
    fn check(&self, text: &str) -> Result<Vec<String>> {
        let refuse = |why: String| Error::Invalid(format!("nothing was saved: {why}"));
        let file = config::parse(text).map_err(|e| refuse(explain(text, &e)))?;
        let read = |cli: &Cli| -> Result<Config> {
            let c = config::apply(file.clone(), cli)?;
            c.web_target()?;
            Ok(c)
        };
        let alone = read(&options(&[]));
        let same = read(&self.options());
        // a file may count on --sl or --pg being given
        if let (Err(e), Err(_)) = (&alone, &same) {
            return Err(refuse(e.to_string()));
        }
        let mut warnings = Vec::new();
        match same.and_then(|c| c.url().map(|_| c)) {
            Err(e) => warnings.push(format!(
                "Started again with the same options, smt will stop with: {e}"
            )),
            Ok(c) => {
                let listen = c.web.listen.as_deref().and_then(|l| l.parse().ok());
                if let Some(l) = listen.filter(|l: &SocketAddr| !l.ip().is_loopback())
                    && !self.given.contains(&"--listen")
                    && !self.given.contains(&"--in-container")
                {
                    warnings.push(format!(
                        "smt serve --edit won't start on {l}, which other machines can reach."
                    ));
                }
            }
        }
        Ok(warnings)
    }

    /// This run's options that [`config::apply`] looks at. It asks only whether a user and a
    /// password were given, so the real ones aren't kept.
    fn options(&self) -> Cli {
        let mut args = Vec::new();
        if self.given.contains(&"--sl or --pg") {
            args.push(if self.pg { "--pg" } else { "--sl" });
        }
        if let Some(db) = &self.db {
            args.extend(["--db", db]);
        }
        for o in ["-u", "-p"] {
            if self.given.contains(&o) {
                args.extend([o, "given"]);
            }
        }
        options(&args)
    }
}

fn options(args: &[&str]) -> Cli {
    Cli::parse_from(["smt"].iter().chain(args).chain(&["serve"]))
}

fn io(path: &Path, e: &std::io::Error) -> Error {
    Error::Config(format!("{}: {e}", path.display()))
}

/// The text as a document to change, if smt can read it as its configuration.
fn document(text: &str) -> std::result::Result<DocumentMut, String> {
    config::parse(text).map_err(|e| explain(text, &e))?;
    // the parser above has read it, so this one does
    text.parse()
        .map_err(|_| "it isn't TOML this page can change".to_string())
}

/// A parse error without anything from the file but the names of its keys: the error's own
/// text quotes the line, and the value, which may be the password.
fn explain(text: &str, e: &toml::de::Error) -> String {
    let m = e.message();
    let why = match m.rsplit_once(", expected ") {
        Some((what, _)) if what.starts_with("unknown field") => m.to_string(),
        Some((_, expected)) => format!("expected {expected}"),
        None => m.to_string(),
    };
    match e.span().and_then(|s| text.get(..s.start)) {
        Some(before) => format!("line {}: {why}", before.matches('\n').count() + 1),
        None => why,
    }
}

/// The value typed, as TOML, or why it can't be one. No error says what was typed.
fn value(s: &Setting, v: &Json) -> Result<Value> {
    let number = |most: u64, why: &str| {
        v.as_u64()
            .filter(|n| *n <= most)
            .and_then(|n| i64::try_from(n).ok())
            .map(Value::from)
            .ok_or_else(|| s.invalid(why))
    };
    match s.kind {
        Kind::Port if v.as_u64() == Some(0) => Err(s.invalid("a port is 1 to 65535")),
        Kind::Port => number(u16::MAX.into(), "a port is 1 to 65535"),
        Kind::Seconds => number(i64::MAX as u64, "it's a whole number of seconds, 0 or more"),
        Kind::Backend | Kind::Text | Kind::Listen | Kind::Secret => {
            let t = v.as_str().ok_or_else(|| s.invalid("it must be text"))?;
            if t.is_empty() {
                return Err(s.invalid("it's empty: take the setting out instead"));
            }
            if t.chars().any(char::is_control) {
                return Err(s.invalid("it can't have line breaks or control characters"));
            }
            if s.kind == Kind::Backend && !["sqlite", "postgres"].contains(&t) {
                return Err(s.invalid("it's sqlite or postgres"));
            }
            if s.kind == Kind::Listen && t.parse::<SocketAddr>().is_err() {
                return Err(s.invalid("it must be an address and port, like 127.0.0.1:8470"));
            }
            Ok(Value::from(t))
        }
    }
}

// ------------------------------------------------------------------ the document

/// The setting as the file has it.
fn item<'a>(doc: &'a DocumentMut, s: &Setting) -> Option<&'a Item> {
    if s.table.is_empty() {
        doc.get(s.name)
    } else {
        doc.get(s.table)?.as_table_like()?.get(s.name)
    }
}

/// The table `name`, written at the end of the file if it isn't there.
fn table<'a>(doc: &'a mut DocumentMut, name: &str) -> &'a mut dyn TableLike {
    if !doc.contains_key(name) {
        let mut t = Table::new();
        // after the comments the file ends with: they belong to what's above them
        let end = text_of(Some(doc.trailing()));
        let gap = if doc.is_empty() && end.is_empty() {
            ""
        } else {
            "\n"
        };
        let line = if end.is_empty() || end.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        t.decor_mut().set_prefix(format!("{end}{line}{gap}"));
        doc.set_trailing("");
        doc.insert(name, Item::Table(t));
    }
    doc[name]
        .as_table_like_mut()
        .expect("the configuration's tables were read as tables")
}

fn set(doc: &mut DocumentMut, s: &Setting, mut new: Value) {
    let t: &mut dyn TableLike = if s.table.is_empty() {
        doc.as_table_mut()
    } else {
        table(doc, s.table)
    };
    match t.get_mut(s.name).and_then(Item::as_value_mut) {
        Some(old) => {
            let same = match (&*old, &new) {
                (Value::String(a), Value::String(b)) => a.value() == b.value(),
                (Value::Integer(a), Value::Integer(b)) => a.value() == b.value(),
                _ => false,
            };
            if !same {
                // the comment on its line, and the space around it
                *new.decor_mut() = old.decor().clone();
                *old = new;
            }
        }
        None => {
            t.insert(s.name, Item::Value(new));
        }
    }
}

/// Takes a setting out of the file. The comments above it stay, before what follows it; one
/// on its own line goes with it.
fn remove(doc: &mut DocumentMut, s: &Setting) {
    if item(doc, s).is_none() {
        return;
    }
    let mut kept = String::new();
    let mut keep = |prefix: Option<&toml_edit::RawString>| {
        let p = text_of(prefix);
        if p.contains('#') {
            kept.push_str(&p);
        }
    };
    let mut position = None;
    let mut next = None;
    let whole = s.table == "sqlite"; // it can't be without its path
    if s.table.is_empty() {
        keep(doc.key(s.name).and_then(|k| k.leaf_decor().prefix()));
        next = after(doc.as_table(), s.name);
        doc.remove(s.name);
    } else {
        match &mut doc[s.table] {
            Item::Table(t) => {
                position = t.position();
                if whole {
                    keep(t.decor().prefix());
                }
                keep(t.key(s.name).and_then(|k| k.leaf_decor().prefix()));
                if !whole {
                    next = after(t, s.name);
                }
                t.remove(s.name);
            }
            Item::Value(Value::InlineTable(t)) => {
                InlineTable::remove(t, s.name);
            }
            _ => {}
        }
        if whole {
            doc.remove(s.table);
        }
    }
    if kept.is_empty() {
        return;
    }
    if let Some(next) = next {
        let t = if s.table.is_empty() {
            doc.as_table_mut()
        } else {
            doc[s.table].as_table_mut().expect("it was one above")
        };
        if let Some(mut k) = t.key_mut(&next) {
            let d = k.leaf_decor_mut();
            let own = text_of(d.prefix());
            d.set_prefix(kept + &own);
        }
        return;
    }
    let below = doc
        .iter_mut()
        .filter_map(|(_, i)| i.as_table_mut())
        .filter(|t| !t.is_dotted() && t.position() > position)
        .min_by_key(|t| t.position());
    if let Some(t) = below {
        let own = text_of(t.decor().prefix());
        t.decor_mut().set_prefix(kept + &own);
    } else {
        let own = text_of(Some(doc.trailing()));
        doc.set_trailing(kept + &own);
    }
}

/// The key written after `name` in the same table.
fn after(t: &Table, name: &str) -> Option<String> {
    t.iter()
        .skip_while(|(k, _)| *k != name)
        .skip(1)
        .find(|(_, i)| i.is_value())
        .map(|(k, _)| k.to_string())
}

fn text_of(r: Option<&toml_edit::RawString>) -> String {
    r.and_then(|r| r.as_str()).unwrap_or("").to_string()
}

/// `new` with the line ends of `old`: a file written on Windows keeps them.
pub(crate) fn like(old: &str, new: String) -> String {
    let new = new.replace("\r\n", "\n");
    if old.contains("\r\n") {
        new.replace('\n', "\r\n")
    } else {
        new
    }
}

// ------------------------------------------------------------------ the file

/// Puts `text` in the file's place in one step: written beside it, then renamed over it. The
/// file's permissions are kept; one that's read-only is left alone.
pub(crate) fn replace(path: &Path, text: &str) -> Result<()> {
    // where a link leads, so the link itself stays
    let real = path.canonicalize().map_err(|e| io(path, &e))?;
    let access = std::fs::metadata(&real)
        .map_err(|e| io(path, &e))?
        .permissions();
    if access.readonly() {
        return Err(Error::Invalid(format!(
            "{} is read-only, so nothing was saved",
            path.display()
        )));
    }
    let name = real.file_name().unwrap_or_default().to_string_lossy();
    let temp = real.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    // one a crash left behind
    let _ = std::fs::remove_file(&temp);
    let written = write(&temp, text)
        .and_then(|()| std::fs::set_permissions(&temp, access))
        .and_then(|()| std::fs::rename(&temp, &real));
    written.map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        io(path, &e)
    })
}

fn write(path: &Path, text: &str) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    // it holds the password: nobody else's from the start
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changed(text: &str, changes: &[(&str, Json)]) -> String {
        let mut doc = document(text).unwrap();
        for s in SETTINGS {
            for (_, v) in changes.iter().filter(|(k, _)| *k == s.key()) {
                if v.is_null() {
                    remove(&mut doc, s);
                } else {
                    set(&mut doc, s, value(s, v).unwrap());
                }
            }
        }
        let new = like(text, doc.to_string());
        config::parse(&new).unwrap_or_else(|e| panic!("{e}\n{new}"));
        new
    }

    /// The names a table of the configuration takes, from its own refusal of another.
    fn names(text: &str) -> Vec<String> {
        let e = config::parse(text).unwrap_err();
        let (_, list) = e.message().split_once(", expected ").unwrap();
        list.split('`').skip(1).step_by(2).map(Into::into).collect()
    }

    #[test]
    fn every_setting_the_configuration_reads_is_here() {
        let mut all = names("zzz = 1");
        all.retain(|n| !["sqlite", "postgres", "web"].contains(&n.as_str()));
        for t in ["sqlite", "postgres", "web"] {
            all.extend(
                names(&format!("[{t}]\nzzz = 1"))
                    .iter()
                    .map(|n| format!("{t}.{n}")),
            );
        }
        let mut here: Vec<String> = SETTINGS.iter().map(Setting::key).collect();
        all.sort();
        here.sort();
        assert_eq!(here, all);
    }

    #[test]
    fn a_change_keeps_the_rest_of_the_file() {
        let example = include_str!("../smt.example.toml").replace("\r\n", "\n");
        assert_eq!(changed(&example, &[]), example);
        let new = changed(
            &example,
            &[
                ("postgres.port", json!(6000)),
                ("web.listen", json!("127.0.0.1:9000")),
            ],
        );
        let expect = example
            .replace("port = 5432 ", "port = 6000 ")
            .replace("listen = \"127.0.0.1:8470\"", "listen = \"127.0.0.1:9000\"");
        assert_ne!(new, example);
        assert_eq!(new, expect);
        // and with a Windows file's line ends
        let crlf = example.replace('\n', "\r\n");
        let new = changed(
            &crlf,
            &[
                ("postgres.port", json!(6000)),
                ("web.listen", json!("127.0.0.1:9000")),
            ],
        );
        assert_eq!(new, expect.replace('\n', "\r\n"));
    }

    #[test]
    fn a_setting_taken_out_leaves_the_comments_above_it() {
        let text = "# mine\ndatabase = \"sqlite\"\n\n# the file\n[sqlite]\n# here\npath = \"w.db\"\n\
                    \n# the site\n[web]\n# often\nreload = 5 # secs\n# help\nassets = \"a\"\n";
        assert_eq!(
            changed(text, &[("web.reload", Json::Null)]),
            text.replace("reload = 5 # secs\n", "")
        );
        assert_eq!(
            changed(text, &[("web.assets", Json::Null)]),
            text.replace("assets = \"a\"\n", "")
        );
        assert_eq!(
            changed(text, &[("database", Json::Null)]),
            text.replace("database = \"sqlite\"\n", "")
        );
        // [sqlite] can't be without its path
        assert_eq!(
            changed(text, &[("sqlite.path", Json::Null)]),
            text.replace("[sqlite]\n", "")
                .replace("path = \"w.db\"\n", "")
        );
    }

    #[test]
    fn a_new_setting_goes_into_its_table_and_a_new_table_to_the_end() {
        let text = "[sqlite]\npath = 'w.db'\n# the end\n";
        assert_eq!(
            changed(
                text,
                &[
                    ("web.reload", json!(60)),
                    ("web.assets", json!(r"C:\game\assets"))
                ]
            ),
            "[sqlite]\npath = 'w.db'\n# the end\n\n[web]\nreload = 60\nassets = 'C:\\game\\assets'\n"
        );
        let new = changed(text, &[("database", json!("sqlite"))]);
        assert!(new.starts_with("database = \"sqlite\"\n"), "{new}");
        // tables written the short ways
        for t in [
            "sqlite = { path = 'w.db' }\nweb = { listen = '127.0.0.1:1', reload = 1 }\n",
            "sqlite.path = 'w.db'\nweb.listen = '127.0.0.1:1'\nweb.reload = 1\n",
        ] {
            let new = changed(
                t,
                &[("web.reload", Json::Null), ("web.schema", json!("site"))],
            );
            let f = config::parse(&new).unwrap();
            assert_eq!(f.web.reload, None);
            assert_eq!(f.web.schema.as_deref(), Some("site"));
            assert_eq!(f.web.listen.as_deref(), Some("127.0.0.1:1"));
        }
    }

    #[test]
    fn no_error_quotes_the_file() {
        for text in [
            "[postgres]\npassword = \"hunter2",
            "[postgres]\npassword = hunter2",
            "[postgres]\npassword = 'hunter2' hunter2",
            "[postgres]\npassword = \"\"\"\nhunter2",
            "[postgres]\npassword = \"hunter2\\q\"",
            "[postgres]\npassword = [\"hunter2\"]",
            "[postgres]\npassword = { hunter2 = 1 }",
            "[postgres]\nport = \"hunter2, expected hunter\"",
            "[postgres]\npassword = 'x'\npassword = 'hunter2'",
            "[postgres]\npassword 'hunter2'",
            "[postgres]\npassword =\nhunter2",
            "postgres = 'hunter2'",
            "database = 'hunter2'",
        ] {
            let e = document(text).unwrap_err();
            assert!(!e.contains("hunter2"), "{text:?}: {e}");
            assert!(e.starts_with("line "), "{e}");
        }
    }
}
