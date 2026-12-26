//! Changing smt's own configuration file from the page (`/api/edit/settings`, with
//! `smt serve --edit`).

mod common;
use common::{World, world};

use std::path::PathBuf;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use clap::Parser;
use serde_json::{Value, json};
use silvermere_tools::cli::Cli;
use silvermere_tools::config;
use silvermere_tools::settings::Settings;
use silvermere_tools::web::{App, router};
use tower::ServiceExt;

const PATH: &str = "/api/edit/settings";
const PAGE: Option<&str> = Some("http://localhost:8470");
const TEXT: &str = "# my settings\ndatabase = \"postgres\"\n\n[postgres]\nport = 5432 # as usual\n\
                    password = \"hunter2\"\n# the end\n";

/// A page over a configuration file of `text`, in a folder of its own.
struct Page {
    app: axum::Router,
    file: PathBuf,
    _dir: tempfile::TempDir,
    _world: World,
}

impl Page {
    async fn new(text: &str, args: &[&str]) -> Self {
        Self::with(text, args, true).await
    }

    async fn with(text: &str, args: &[&str], edit: bool) -> Self {
        let w = world().await;
        let target = w.web_target();
        silvermere_tools::webdb::build("test", &target, None)
            .await
            .unwrap();
        let live = edit.then(|| w.db.url().to_string());
        let app = App::new(target, None, "test".into(), None, None, None, live)
            .await
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("smt.toml");
        std::fs::write(&file, text).unwrap();
        let cli = Cli::parse_from(["smt", "serve", "--edit"].iter().chain(args));
        app.edit_settings(Settings::new(&file, &cli).unwrap());
        Page {
            app: router(app),
            file,
            _dir: dir,
            _world: w,
        }
    }

    /// The answer, which never has the password.
    async fn call(&self, req: Request<Body>) -> (StatusCode, Value) {
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        assert!(!format!("{:?}", res.headers()).contains("hunter"));
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(!body.contains("hunter"), "the password in {body}");
        let v = serde_json::from_str(&body).unwrap_or_else(|_| json!(body));
        (status, v)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn post(&self, body: &Value, origin: Option<&str>) -> (StatusCode, Value) {
        let mut r = Request::post(PATH)
            .header("host", "localhost:8470")
            .header("content-type", "application/json");
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        self.call(r.body(Body::from(body.to_string())).unwrap())
            .await
    }

    /// A save from a form filled just now.
    async fn save(&self, changes: Value) -> (StatusCode, Value) {
        let version = self.get(PATH).await.1["version"].clone();
        self.post(&json!({"version": version, "changes": changes}), PAGE)
            .await
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.file).unwrap()
    }

    /// The configuration file is the only one in its folder: nothing half written stays.
    fn alone(&self) -> bool {
        std::fs::read_dir(self.file.parent().unwrap())
            .unwrap()
            .count()
            == 1
    }
}

fn setting<'a>(form: &'a Value, key: &str) -> &'a Value {
    let all = form["settings"].as_array().unwrap();
    all.iter().find(|s| s["key"] == key).unwrap()
}

#[tokio::test]
async fn the_form_has_the_file_and_not_the_password() {
    let p = Page::new(TEXT, &[]).await;
    let (_, meta) = p.get("/api/meta").await;
    assert_eq!(meta["settings"], true);
    let (s, f) = p.get(PATH).await;
    assert_eq!(s, StatusCode::OK, "{f}");
    assert_eq!(f["path"], p.file.display().to_string());
    assert_eq!(setting(&f, "database")["value"], "postgres");
    assert_eq!(setting(&f, "postgres.port")["value"], 5432);
    let host = setting(&f, "postgres.host");
    assert_eq!(
        (&host["set"], &host["value"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(host["default"], "localhost");
    let pw = setting(&f, "postgres.password");
    assert_eq!((&pw["set"], &pw["value"]), (&json!(true), &Value::Null));
}

#[tokio::test]
async fn a_save_changes_only_what_it_was_given() {
    let p = Page::new(TEXT, &[]).await;
    let (s, r) = p
        .save(json!({"postgres.port": 6000, "web.reload": 60}))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["warnings"], json!([]));
    let expect = TEXT.replace("5432", "6000") + "\n[web]\nreload = 60\n";
    assert_eq!(p.text(), expect);
    assert!(p.alone());
    // the form that came back can be saved from again: out goes the reload
    let (s, r) = p
        .post(
            &json!({"version": r["form"]["version"], "changes": {"web.reload": null}}),
            PAGE,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(p.text(), expect.replace("reload = 60\n", ""));
}

#[tokio::test]
async fn the_password_is_kept_set_and_removed() {
    let p = Page::new(TEXT, &[]).await;
    let password = |p: &Page| {
        let f = config::parse(&p.text()).unwrap();
        f.postgres.unwrap().password
    };
    p.save(json!({"postgres.user": "sm"})).await;
    assert_eq!(password(&p).as_deref(), Some("hunter2"));
    // `call` checks that no answer has it
    let new = r#"hunter3 "\' # é"#;
    let (s, r) = p.save(json!({"postgres.password": new})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(password(&p).as_deref(), Some(new));
    let (s, r) = p.save(json!({"postgres.password": null})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(setting(&r["form"], "postgres.password")["set"], false);
    assert_eq!(password(&p), None);
}

#[tokio::test]
async fn no_refusal_says_the_password() {
    let p = Page::new(TEXT, &[]).await;
    for bad in [
        json!({"postgres.password": "hunter3\n"}),
        json!({"postgres.password": ["hunter3"]}),
        json!({"postgres.password": ""}),
        json!({"postgres.port": "hunter3"}),
        json!({"database": "hunter3"}),
        json!({"web.listen": "hunter3"}),
        json!("hunter3"),
    ] {
        let (s, _) = p.save(bad.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }
    assert_eq!(p.text(), TEXT);
    // a file broken by hand: its errors would quote the line
    for broken in [
        "[postgres]\npassword = \"hunter2\n",
        "[postgres]\npassword = hunter2\n",
        "[postgres]\npassword = [\"hunter2\"]\n",
    ] {
        std::fs::write(&p.file, broken).unwrap();
        let (s, r) = p.get(PATH).await;
        assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(r["error"].as_str().unwrap().contains("line 2"), "{r}");
        assert_eq!(p.text(), broken);
    }
}

#[tokio::test]
async fn a_file_changed_since_is_left_alone() {
    let p = Page::new(TEXT, &[]).await;
    let (_, f) = p.get(PATH).await;
    let by_hand = format!("{TEXT}# a line more\n");
    std::fs::write(&p.file, &by_hand).unwrap();
    let body = json!({"version": f["version"], "changes": {"postgres.port": 1}});
    let (s, r) = p.post(&body, PAGE).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(r["error"].as_str().unwrap().contains("has changed"), "{r}");
    assert_eq!(p.text(), by_hand);
}

#[tokio::test]
async fn what_smt_couldnt_read_isnt_written() {
    let both = "database = \"sqlite\"\n[sqlite]\npath = \"w.db\"\n[postgres]\n";
    let p = Page::new(both, &[]).await;
    for (bad, why) in [
        (json!({"database": null}), "the configuration needs"),
        (json!({"sqlite.path": null}), "no [sqlite] table"),
        (json!({"web.database": "w.db"}), "the live database"),
        (json!({"postgres.port": 65536}), "1 to 65535"),
        (json!({"postgres.port": 0}), "1 to 65535"),
        (json!({"web.reload": -1}), "whole number"),
        (json!({"web.reload": 1.5}), "whole number"),
        (json!({"web.listen": "localhost:8470"}), "address and port"),
        (json!({"web.port": 1}), "no setting web.port"),
    ] {
        let (s, r) = p.save(bad.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {r}");
        assert!(r["error"].as_str().unwrap().contains(why), "{bad}: {r}");
    }
    assert_eq!(p.text(), both);
    assert!(p.alone());
}

#[tokio::test]
async fn postgres_can_be_picked_with_nothing_but_its_defaults() {
    let p = Page::new("[sqlite]\npath = \"w.db\"\n", &[]).await;
    let (s, r) = p.save(json!({"database": "postgres"})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let c = config::parse(&p.text()).unwrap();
    assert_eq!(c.postgres.unwrap().host, "localhost");
}

#[tokio::test]
async fn it_warns_of_what_keeps_smt_from_starting() {
    let p = Page::new(TEXT, &[]).await;
    let (s, r) = p.save(json!({"web.listen": "0.0.0.0:8470"})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let w = r["warnings"][0].as_str().unwrap();
    assert!(w.contains("won't start on 0.0.0.0:8470"), "{w}");
    let (_, r) = p
        .save(json!({"web.listen": null, "database": "sqlite", "sqlite.path": "no/such.db"}))
        .await;
    let w = r["warnings"][0].as_str().unwrap();
    assert!(w.contains("no SQLite database at"), "{w}");
}

#[tokio::test]
async fn settings_from_the_command_line_are_marked() {
    let args = ["--pg", "-p", "hunter9", "--listen", "127.0.0.1:1"];
    // which of the two is only on the command line
    let text = TEXT.replace("database = \"postgres\"\n", "") + "[sqlite]\npath = \"w.db\"\n";
    let p = Page::new(&text, &args).await;
    let (_, f) = p.get(PATH).await;
    let given: Vec<_> = f["settings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| !s["given"].is_null())
        .map(|s| (s["key"].as_str().unwrap(), s["given"].as_str().unwrap()))
        .collect();
    assert_eq!(
        given,
        [
            ("database", "--pg"),
            ("postgres.password", "-p"),
            ("web.listen", "--listen")
        ]
    );
    // and a file that counts on it can be saved, --listen going over the address
    let (s, r) = p.save(json!({"web.listen": "0.0.0.0:1"})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["warnings"], json!([]));
}

#[tokio::test]
async fn only_with_edit_and_only_from_the_page() {
    let p = Page::with(TEXT, &[], false).await;
    assert_eq!(p.get("/api/meta").await.1["settings"], false);
    assert_eq!(p.get(PATH).await.0, StatusCode::FORBIDDEN);
    let body = json!({"version": "", "changes": {}});
    assert_eq!(p.post(&body, PAGE).await.0, StatusCode::FORBIDDEN);

    let p = Page::new(TEXT, &[]).await;
    let version = p.get(PATH).await.1["version"].clone();
    let mut body = json!({"version": version, "changes": {"postgres.port": 1}});
    for origin in [None, Some("http://elsewhere:8470")] {
        assert_eq!(p.post(&body, origin).await.0, StatusCode::FORBIDDEN);
    }
    body["more"] = json!(1);
    assert_eq!(p.post(&body, PAGE).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(p.text(), TEXT);
}

#[tokio::test]
async fn a_read_only_file_is_left_alone() {
    let p = Page::new(TEXT, &[]).await;
    let was = std::fs::metadata(&p.file).unwrap().permissions();
    let mut locked = was.clone();
    locked.set_readonly(true);
    std::fs::set_permissions(&p.file, locked).unwrap();
    let (s, r) = p.save(json!({"postgres.port": 1})).await;
    // so that the folder can be removed
    std::fs::set_permissions(&p.file, was).unwrap();
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(r["error"].as_str().unwrap().contains("read-only"), "{r}");
    assert_eq!(p.text(), TEXT);
}

#[cfg(unix)]
#[tokio::test]
async fn the_files_permissions_and_a_link_to_it_stay() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let p = Page::new(TEXT, &[]).await;
    let real = p.file.with_file_name("real.toml");
    std::fs::rename(&p.file, &real).unwrap();
    symlink(&real, &p.file).unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
    let (s, r) = p.save(json!({"postgres.port": 1})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert!(p.file.is_symlink());
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    assert!(p.text().contains("port = 1 # as usual"));
}

#[tokio::test]
async fn a_db_address_shows_as_given_and_never_its_password() {
    let given = |f: &Value| -> Vec<String> {
        let all = f["settings"].as_array().unwrap().iter();
        all.filter(|s| s["table"] != "web" && !s["given"].is_null())
            .map(|s| format!("{} {}", s["key"], s["given"]).replace('"', ""))
            .collect()
    };
    let server = [
        "database --db",
        "postgres.host --db",
        "postgres.port --db",
        "postgres.database --db",
    ];
    // nobody in the address: the user and password are still the file's
    let p = Page::new(TEXT, &["--db", "postgres://db:6000/w"]).await;
    assert_eq!(given(&p.get(PATH).await.1), server);
    let p = Page::new(TEXT, &["--db", "postgres://me:hunter9@db:6000/w"]).await;
    let mut all = server.to_vec();
    all.extend(["postgres.user --db", "postgres.password --db"]);
    assert_eq!(given(&p.get(PATH).await.1), all);
    let (s, r) = p.save(json!({"postgres.port": 5433})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["warnings"], json!([]));
}

/// `--db` alone is enough to reach a world, with no configuration file read.
#[tokio::test]
async fn a_command_runs_on_the_db_address() {
    let w = world().await;
    let cli = Cli::parse_from(["smt", "--db", w.db.url(), "characters"]);
    let by_address = silvermere_tools::run(cli).await.unwrap();
    let file = w.config.display().to_string();
    let cli = Cli::parse_from(["smt", "--config", &file, "characters"]);
    assert_eq!(by_address, silvermere_tools::run(cli).await.unwrap());
}
