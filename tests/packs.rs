//! The Packs tab: the installed packs, their READMEs and `pack.toml` (`/api/packs`), and
//! changing one (`/api/edit/packs`, with `smt serve --edit`).

mod common;
use common::{World, world};

use std::path::PathBuf;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use silvermere_tools::web::{App, router};
use tower::ServiceExt;

const PAGE: Option<&str> = Some("http://localhost:8470");
const FORGE: &str = "# the forge\nname = \"forge\"\nversion = \"0.1.0\"\ndescription = \"Makes keys\"\n\
                     requires = \">=1\"\ndepends = [\"tools\"]\n\n[settings]\nheat = 5 # degrees\n";

struct Page {
    app: axum::Router,
    dir: PathBuf,
    _world: World,
}

impl Page {
    async fn new(edit: bool) -> Self {
        let mut w = world().await;
        w.scripts_with(&[
            ("ids.lock", ""),
            ("packs/forge/pack.toml", FORGE),
            (
                "packs/forge/ReadMe.md",
                "# Forge\n\nHot. <script>alert(1)</script>\n",
            ),
            (
                "packs/tools/pack.toml",
                "name = \"tools\"\nversion = \"2.0.0\"\nrequires = \">=1\"\n",
            ),
            ("packs/.hidden/pack.toml", "x"),
        ]);
        Self::over(w, edit).await
    }

    async fn over(w: World, edit: bool) -> Self {
        let target = w.web_target();
        silvermere_tools::webdb::build("test", &target, w.scripts.as_deref())
            .await
            .unwrap();
        let live = edit.then(|| w.db.url().to_string());
        let scripts = w.scripts.clone();
        let app = App::new(
            target,
            scripts.clone(),
            "test".into(),
            None,
            None,
            None,
            live,
        )
        .await
        .unwrap();
        Page {
            app: router(app),
            dir: scripts.unwrap_or_default().join("packs"),
            _world: w,
        }
    }

    async fn call(&self, req: Request<Body>) -> (StatusCode, Value) {
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let v =
            serde_json::from_slice(&body).unwrap_or_else(|_| json!(String::from_utf8_lossy(&body)));
        (status, v)
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.call(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn save(
        &self,
        name: &str,
        was: &str,
        now: &str,
        origin: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut r = Request::post(format!("/api/edit/packs/{name}"))
            .header("host", "localhost:8470")
            .header("content-type", "application/json");
        if let Some(o) = origin {
            r = r.header("origin", o);
        }
        let body = json!({"was": was, "now": now}).to_string();
        self.call(r.body(Body::from(body)).unwrap()).await
    }

    fn forge(&self) -> String {
        std::fs::read_to_string(self.dir.join("forge/pack.toml")).unwrap()
    }
}

#[tokio::test]
async fn the_packs_are_listed_and_shown() {
    let p = Page::new(false).await;
    let (_, meta) = p.get("/api/meta").await;
    assert_eq!(meta["counts"]["packs"], 2);
    let (s, list) = p.get("/api/packs").await;
    assert_eq!(s, StatusCode::OK, "{list}");
    assert_eq!(
        list,
        json!([
            {"id": "forge", "name": "forge", "version": "0.1.0", "description": "Makes keys",
             "readme": true, "problem": null},
            {"id": "tools", "name": "tools", "version": "2.0.0", "description": "",
             "readme": false, "problem": null},
        ])
    );

    let (_, v) = p.get("/api/packs/forge").await;
    assert_eq!(v["readme"]["file"], "ReadMe.md");
    let html = v["readme"]["html"].as_str().unwrap();
    assert!(html.contains("<h3>Forge</h3>"), "{html}");
    assert!(!html.contains("<script"), "{html}");
    assert_eq!(v["manifest"]["text"], FORGE);
    assert_eq!(
        v["about"]["depends"],
        json!([{"name": "tools", "source": null, "installed": true}])
    );
    let (_, v) = p.get("/api/packs/tools").await;
    assert_eq!(v["readme"], Value::Null);
}

#[tokio::test]
async fn only_a_listed_pack_has_a_page() {
    let p = Page::new(true).await;
    std::fs::write(p.dir.parent().unwrap().join("pack.toml"), FORGE).unwrap();
    for name in [
        "nowhere",
        ".hidden",
        "..",
        "%2e%2e",
        "..%2Fpacks%2Fforge",
        "..%5Cpacks%5Cforge",
    ] {
        let (s, v) = p.get(&format!("/api/packs/{name}")).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{name}: {v}");
        let (s, v) = p.save(name, FORGE, FORGE, PAGE).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{name}: {v}");
    }
}

#[tokio::test]
async fn without_a_scripts_folder_there_are_no_packs() {
    let p = Page::over(world().await, true).await;
    let (_, meta) = p.get("/api/meta").await;
    assert_eq!(
        (&meta["scripts"], &meta["counts"]["packs"]),
        (&Value::Null, &json!(0))
    );
    assert_eq!(p.get("/api/packs").await, (StatusCode::OK, json!([])));
    assert_eq!(p.get("/api/packs/forge").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_save_writes_the_text_and_runs_the_packs_again() {
    let p = Page::new(true).await;
    let built = p.get("/api/meta").await.1["loaded_at"].clone();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let now = FORGE.replace("heat = 5", "heat = 9");
    let (s, r) = p.save("forge", FORGE, &now, PAGE).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!((&r["warnings"], &r["stale"]), (&json!([]), &Value::Null));
    assert_eq!(p.forge(), now);
    assert_ne!(p.get("/api/meta").await.1["loaded_at"], built);
    // nothing half written stays
    assert_eq!(std::fs::read_dir(p.dir.join("forge")).unwrap().count(), 2);

    // over a file that changed since
    let (s, r) = p.save("forge", FORGE, FORGE, PAGE).await;
    assert_eq!(s, StatusCode::CONFLICT, "{r}");
    assert_eq!(p.forge(), now);
}

#[tokio::test]
async fn a_windows_files_line_ends_are_kept() {
    let p = Page::new(true).await;
    let crlf = FORGE.replace('\n', "\r\n");
    std::fs::write(p.dir.join("forge/pack.toml"), &crlf).unwrap();
    // as a browser's text field has it
    let now = FORGE.replace("heat = 5", "heat = 9");
    let (s, r) = p.save("forge", &crlf, &now, PAGE).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(p.forge(), now.replace('\n', "\r\n"));
}

#[tokio::test]
async fn a_text_the_server_couldnt_read_is_refused() {
    let p = Page::new(true).await;
    for (from, to, why) in [
        ("heat = 5", "heat = ", "line 9"),
        ("name = \"forge\"", "name = \"anvil\"", "folder is `forge`"),
        ("version = \"0.1.0\"\n", "", "version"),
        ("requires = \">=1\"", "requires = \"1\"", "requires"),
        ("[settings]", "[setings]", "setings"),
    ] {
        let (s, r) = p.save("forge", FORGE, &FORGE.replace(from, to), PAGE).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{r}");
        let said = r["error"].as_str().unwrap();
        assert!(
            said.contains("nothing was saved") && said.contains(why),
            "{said}"
        );
    }
    assert_eq!(p.forge(), FORGE);
}

#[tokio::test]
async fn what_stops_the_server_is_warned_of_and_can_be_put_right() {
    let p = Page::new(true).await;
    let now = FORGE.replace("\"tools\"", "\"bellows\"");
    let (s, r) = p.save("forge", FORGE, &now, PAGE).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert!(
        r["warnings"][0].as_str().unwrap().contains("bellows"),
        "{r}"
    );
    let (_, meta) = p.get("/api/meta").await;
    assert!(
        meta["build"]["pack_error"]
            .as_str()
            .unwrap()
            .contains("bellows")
    );
    let (s, r) = p.save("forge", &now, FORGE, PAGE).await;
    assert_eq!((s, &r["warnings"]), (StatusCode::OK, &json!([])));
    assert_eq!(
        p.get("/api/meta").await.1["build"]["pack_error"],
        Value::Null
    );
}

#[tokio::test]
async fn a_broken_pack_is_listed_with_its_problem_and_text() {
    let p = Page::new(false).await;
    std::fs::write(p.dir.join("forge/pack.toml"), "name = ").unwrap();
    std::fs::remove_file(p.dir.join("tools/pack.toml")).unwrap();
    let (_, list) = p.get("/api/packs").await;
    assert!(
        list[0]["problem"].as_str().unwrap().contains("line 1"),
        "{list}"
    );
    assert_eq!(list[1]["problem"], "no pack.toml");
    let (_, v) = p.get("/api/packs/forge").await;
    assert_eq!(
        (&v["manifest"]["text"], &v["about"]),
        (&json!("name = "), &Value::Null)
    );
    let (s, v) = p.get("/api/packs/tools").await;
    assert_eq!((s, &v["manifest"]["text"]), (StatusCode::OK, &Value::Null));
}

#[tokio::test]
async fn a_change_needs_edit_and_must_come_from_the_page() {
    let p = Page::new(false).await;
    let now = FORGE.replace("heat = 5", "heat = 9");
    assert_eq!(
        p.save("forge", FORGE, &now, PAGE).await.0,
        StatusCode::FORBIDDEN
    );
    let p = Page::new(true).await;
    for origin in [None, Some("http://example.com")] {
        assert_eq!(
            p.save("forge", FORGE, &now, origin).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(p.forge(), FORGE);
}

/// A pack may hold a link that leads out of its folder.
#[cfg(unix)]
#[tokio::test]
async fn a_link_isnt_followed() {
    let p = Page::new(true).await;
    let secret = p.dir.parent().unwrap().join("secret");
    std::fs::write(&secret, "hunter2").unwrap();
    for file in ["README.md", "pack.toml"] {
        let _ = std::fs::remove_file(p.dir.join("tools").join(file));
        std::os::unix::fs::symlink(&secret, p.dir.join("tools").join(file)).unwrap();
    }
    let (s, v) = p.get("/api/packs/tools").await;
    assert_eq!(s, StatusCode::OK);
    assert!(!v.to_string().contains("hunter2"), "{v}");
    assert!(v["readme_error"].as_str().unwrap().contains("plain file"));
}
