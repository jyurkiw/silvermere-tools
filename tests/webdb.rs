//! The website database: built from the live database and the packs, secrets left out, the
//! packs' records and their origins kept, rebuilt from scratch, and (on PostgreSQL) each
//! pack's own tables cloned beside it.

mod common;

use common::{V, World, world};
use silvermere_db::dialect::Dialect;
use silvermere_tools::db::{self, Db};
use silvermere_tools::webdb;

const MANIFEST: &str = "name = \"forge\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n";

const FORGE: &str = "
    sm.define.item{ id = 'bone_key', like = 1, name = 'bone key' }
    sm.define.item{ change = 1, name = 'old longsword' }
    sm.define.help{ words = 'forge', text = 'The forge glows.' }
";

/// A world with a sword, an account with secrets, and the forge pack.
async fn forge() -> World {
    let mut w = world().await;
    w.insert("items", &[("number", V::I(1)), ("name", V::T("longsword"))])
        .await;
    w.character("Tess", "Quill", &[("suicpw", V::T("hunter2-suicide"))])
        .await;
    w.db.pool()
        .execute_sql(
            "UPDATE accounts SET password_hash = 'argon2-hunter2', email = 'tess@example.com'",
        )
        .await;
    w.scripts_with(&[
        ("packs/forge/pack.toml", MANIFEST),
        ("packs/forge/forge.lua", FORGE),
    ]);
    w
}

/// Runs raw SQL on a pool, for the tests.
trait Exec {
    async fn execute_sql(&self, sql: &str);
}

impl Exec for sqlx::AnyPool {
    async fn execute_sql(&self, sql: &str) {
        sqlx::query(sqlx::AssertSqlSafe(sql.to_string()))
            .execute(self)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
}

async fn web(w: &World) -> Db {
    Db::open(&w.web_target().url()).await.unwrap()
}

async fn text(db: &Db, sql: &str) -> Option<String> {
    let row = db.row(sql, &[]).await.unwrap()?;
    use sqlx::Row;
    row.try_get::<Option<String>, _>(0).unwrap()
}

async fn int(db: &Db, sql: &str) -> i64 {
    let row = db.row(sql, &[]).await.unwrap().unwrap();
    db::int(&row, "n").unwrap()
}

#[tokio::test]
async fn the_packs_records_and_their_origins_are_in_the_build_and_not_the_live_world() {
    let w = forge().await;
    let report = webdb::build("test", &w.web_target(), w.scripts.as_deref())
        .await
        .unwrap();
    assert_eq!(report.pack_error, None);
    assert_eq!(report.packs, ["forge"]);
    assert_eq!((report.added, report.changed), (2, 1), "{report:?}");

    let db = web(&w).await;
    assert_eq!(
        text(&db, "SELECT name FROM items WHERE number = 1")
            .await
            .as_deref(),
        Some("old longsword")
    );
    let key = int(&db, "SELECT number AS n FROM items WHERE name = 'bone key'").await;
    assert_eq!(
        text(&db, "SELECT text FROM help_topics WHERE words = 'forge'")
            .await
            .as_deref(),
        Some("The forge glows.")
    );
    // where each came from, in definition order
    let rows = db
        .rows(
            "SELECT kind, \"key\", pack, new FROM web_origins ORDER BY seq",
            &[],
        )
        .await
        .unwrap();
    let got: Vec<(String, String, String, i64)> = rows
        .iter()
        .map(|r| {
            (
                db::text(r, "kind").unwrap(),
                db::text(r, "key").unwrap(),
                db::text(r, "pack").unwrap(),
                db::int(r, "new").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("item".into(), key.to_string(), "forge".into(), 1),
            ("item".into(), "1".into(), "forge".into(), 0),
            ("help".into(), "forge".into(), "forge".into(), 1),
        ]
    );
    // the stock sword before and after
    let before = text(
        &db,
        "SELECT before FROM web_before WHERE kind = 'item' AND \"key\" = '1'",
    )
    .await
    .unwrap();
    let after = text(
        &db,
        "SELECT after FROM web_before WHERE kind = 'item' AND \"key\" = '1'",
    )
    .await
    .unwrap();
    assert!(before.contains("\"longsword\""), "{before}");
    assert!(after.contains("\"old longsword\""), "{after}");
    assert_eq!(
        text(
            &db,
            &format!("SELECT before FROM web_before WHERE \"key\" = '{key}'")
        )
        .await,
        None,
        "a new record has no before"
    );
    assert_eq!(
        text(&db, "SELECT version FROM web_packs WHERE name = 'forge'")
            .await
            .as_deref(),
        Some("0.1.0")
    );
    assert_eq!(text(&db, "SELECT pack_error FROM web_build").await, None);
    db.close().await;

    // the live world is as it was
    let live = Db::open(w.db.url()).await.unwrap();
    assert_eq!(
        text(&live, "SELECT name FROM items WHERE number = 1")
            .await
            .as_deref(),
        Some("longsword")
    );
    assert_eq!(int(&live, "SELECT count(*) AS n FROM items").await, 1);
    live.close().await;
}

#[tokio::test]
async fn secrets_and_moderation_stay_out_of_the_build() {
    let w = forge().await;
    webdb::build("test", &w.web_target(), None).await.unwrap();
    let db = web(&w).await;
    assert_eq!(
        text(&db, "SELECT password_hash FROM accounts")
            .await
            .as_deref(),
        Some("")
    );
    assert_eq!(text(&db, "SELECT email FROM accounts").await, None);
    assert_eq!(
        text(&db, "SELECT suicpw FROM characters").await.as_deref(),
        Some("")
    );
    assert_eq!(
        text(&db, "SELECT firstname FROM characters")
            .await
            .as_deref(),
        Some("Tess")
    );
    assert_eq!(int(&db, "SELECT count(*) AS n FROM events").await, 0);
    db.close().await;
}

#[tokio::test]
async fn a_rebuild_starts_from_scratch() {
    let w = forge().await;
    let target = w.web_target();
    webdb::build("test", &target, w.scripts.as_deref())
        .await
        .unwrap();
    w.insert("items", &[("number", V::I(2)), ("name", V::T("dagger"))])
        .await;
    webdb::build("test", &target, w.scripts.as_deref())
        .await
        .unwrap();
    let db = web(&w).await;
    assert_eq!(int(&db, "SELECT count(*) AS n FROM items").await, 3);
    // one help topic and one set of origins: nothing added twice
    assert_eq!(
        int(
            &db,
            "SELECT count(*) AS n FROM help_topics WHERE words = 'forge'"
        )
        .await,
        1
    );
    assert_eq!(int(&db, "SELECT count(*) AS n FROM web_origins").await, 3);
    db.close().await;
}

#[tokio::test]
async fn a_broken_pack_builds_the_world_without_the_packs_and_says_why() {
    let mut w = forge().await;
    w.scripts_with(&[(
        "packs/forge/forge.lua",
        "sm.define.item{ change = 1, name = ",
    )]);
    let report = webdb::build("test", &w.web_target(), w.scripts.as_deref())
        .await
        .unwrap();
    assert!(report.pack_error.is_some());
    let db = web(&w).await;
    assert_eq!(
        text(&db, "SELECT name FROM items WHERE number = 1")
            .await
            .as_deref(),
        Some("longsword")
    );
    let why = text(&db, "SELECT pack_error FROM web_build").await.unwrap();
    assert!(why.contains("forge.lua"), "{why}");
    assert_eq!(int(&db, "SELECT count(*) AS n FROM web_packs").await, 1);
    db.close().await;
}

/// A pack's new text goes in beside the copied ones: the copy's own row ids (a sequence, on
/// PostgreSQL) carry on after the rows it took.
#[tokio::test]
async fn a_packs_new_rows_get_ids_after_the_copied_ones() {
    let mut w = world().await;
    for n in 1..=3 {
        w.insert(
            "text_blocks",
            &[
                ("part", V::I(0)),
                ("number", V::I(n)),
                ("text", V::T("stock")),
            ],
        )
        .await;
    }
    w.scripts_with(&[
        ("packs/forge/pack.toml", MANIFEST),
        (
            "packs/forge/forge.lua",
            "sm.define.text{ id = 'forge_sign', text = 'Mind the sparks.' }",
        ),
    ]);
    let report = webdb::build("test", &w.web_target(), w.scripts.as_deref())
        .await
        .unwrap();
    assert_eq!(report.pack_error, None);
    assert_eq!(report.added, 1, "{report:?}");
    let db = web(&w).await;
    assert_eq!(int(&db, "SELECT count(*) AS n FROM text_blocks").await, 4);
    assert_eq!(
        int(
            &db,
            "SELECT count(*) AS n FROM text_blocks WHERE text LIKE 'Mind the sparks.%'"
        )
        .await,
        1
    );
    db.close().await;
}

/// PostgreSQL: a pack's own schema is cloned beside the build, its foreign key to
/// silvermere's items pointing at the build's items.
#[tokio::test]
async fn a_packs_own_tables_are_cloned_on_postgres() {
    let mut w = forge().await;
    if w.db.dialect() != Dialect::Postgres {
        return;
    }
    let pack_schema = format!("cv_{}", std::process::id());
    let live_schema: String = sqlx::query_scalar("SELECT current_schema()::text")
        .fetch_one(&w.db.pool())
        .await
        .unwrap();
    let pool = w.db.pool();
    pool.execute_sql(&format!("DROP SCHEMA IF EXISTS {pack_schema} CASCADE"))
        .await;
    pool.execute_sql(&format!("CREATE SCHEMA {pack_schema}"))
        .await;
    pool.execute_sql(&format!(
        "CREATE TABLE {pack_schema}.cargo (id integer PRIMARY KEY, \
         item integer NOT NULL REFERENCES {live_schema}.items (number), \
         note varchar(40) DEFAULT 'none')"
    ))
    .await;
    pool.execute_sql(&format!(
        "INSERT INTO {pack_schema}.cargo VALUES (7, 1, 'swords for the camp')"
    ))
    .await;
    w.scripts_with(&[(
        "packs/forge/pack.toml",
        &format!("{MANIFEST}\n[data]\ndb_support = true\nschema_name = \"{pack_schema}\"\n"),
    )]);
    let target = w.web_target();
    let report = webdb::build("test", &target, w.scripts.as_deref())
        .await
        .unwrap();
    assert_eq!(report.pack_tables, 1, "{report:?}");
    let webdb::Target::Postgres { schema, .. } = &target else {
        unreachable!()
    };
    let db = web(&w).await;
    assert_eq!(
        text(
            &db,
            &format!("SELECT note FROM {schema}__{pack_schema}.cargo WHERE id = 7")
        )
        .await
        .as_deref(),
        Some("swords for the camp")
    );
    // the clone's foreign key refers to the build's items
    let refers = text(
        &db,
        &format!(
            "SELECT fn.nspname::text FROM pg_constraint c \
             JOIN pg_class fc ON fc.oid = c.confrelid JOIN pg_namespace fn ON fn.oid = fc.relnamespace \
             WHERE c.contype = 'f' AND c.conrelid = '{schema}__{pack_schema}.cargo'::regclass"
        ),
    )
    .await;
    assert_eq!(refers.as_deref(), Some(schema.as_str()));
    assert_eq!(
        int(
            &db,
            "SELECT tables_copied AS n FROM web_packs WHERE name = 'forge'"
        )
        .await,
        1
    );
    db.close().await;
    for s in [
        pack_schema.clone(),
        format!("{schema}__{pack_schema}"),
        schema.clone(),
    ] {
        pool.execute_sql(&format!("DROP SCHEMA IF EXISTS {s} CASCADE"))
            .await;
    }
}

/// PostgreSQL: a pack whose tables can't be copied (a generated column) is reported, and
/// the packs after it and the world are still built.
#[tokio::test]
async fn a_pack_whose_tables_cant_be_cloned_loses_only_its_own() {
    let mut w = forge().await;
    if w.db.dialect() != Dialect::Postgres {
        return;
    }
    let pool = w.db.pool();
    let (bad, good) = (
        format!("bad_{}", std::process::id()),
        format!("good_{}", std::process::id()),
    );
    for (s, cols) in [
        (
            &bad,
            "a integer, b integer GENERATED ALWAYS AS (a + 1) STORED",
        ),
        (&good, "a integer"),
    ] {
        pool.execute_sql(&format!("DROP SCHEMA IF EXISTS {s} CASCADE"))
            .await;
        pool.execute_sql(&format!("CREATE SCHEMA {s}")).await;
        pool.execute_sql(&format!("CREATE TABLE {s}.t ({cols})"))
            .await;
        pool.execute_sql(&format!("INSERT INTO {s}.t (a) VALUES (1)"))
            .await;
    }
    let manifest = |name: &str, schema: &str| {
        format!(
            "name = \"{name}\"\nversion = \"0.1.0\"\nrequires = \">=1\"\n\n\
             [data]\ndb_support = true\nschema_name = \"{schema}\"\n"
        )
    };
    w.scripts_with(&[
        ("packs/abad/pack.toml", &manifest("abad", &bad)),
        ("packs/zgood/pack.toml", &manifest("zgood", &good)),
    ]);
    let target = w.web_target();
    webdb::build("test", &target, w.scripts.as_deref())
        .await
        .unwrap();
    let webdb::Target::Postgres { schema, .. } = &target else {
        unreachable!()
    };
    let db = web(&w).await;
    assert!(
        text(&db, "SELECT error FROM web_packs WHERE name = 'abad'")
            .await
            .is_some()
    );
    assert_eq!(
        text(&db, "SELECT error FROM web_packs WHERE name = 'zgood'").await,
        None
    );
    assert_eq!(
        int(
            &db,
            &format!("SELECT count(*) AS n FROM {schema}__{good}.t")
        )
        .await,
        1
    );
    assert_eq!(int(&db, "SELECT count(*) AS n FROM characters").await, 1);
    db.close().await;
    for s in [bad, format!("{schema}__{good}"), good, schema.clone()] {
        pool.execute_sql(&format!("DROP SCHEMA IF EXISTS {s} CASCADE"))
            .await;
    }
}

#[tokio::test]
async fn a_packs_races_are_in_the_build() {
    let mut w = world().await;
    w.insert("races", &[("number", V::I(1)), ("name", V::T("Human"))])
        .await;
    w.scripts_with(&[
        ("packs/forge/pack.toml", MANIFEST),
        (
            "packs/forge/forge.lua",
            "sm.define.race{ id = 'gnome', name = 'Gnome', exp = 15,
               strength = '30-80', intellect = '50-120', willpower = '40-100',
               agility = '45-115', health = '35-95', charm = '40-105',
               abilities = { { name = 'ColdDefence', value = 10 } } }
             sm.define.race{ change = sm.stock.race('Human'), exp = 5 }",
        ),
    ]);
    let report = webdb::build("test", &w.web_target(), w.scripts.as_deref())
        .await
        .unwrap();
    assert_eq!(report.pack_error, None);
    assert_eq!((report.added, report.changed), (1, 1), "{report:?}");

    let db = web(&w).await;
    let gnome = int(&db, "SELECT number AS n FROM races WHERE name = 'Gnome'").await;
    for (sql, is) in [
        ("SELECT exp AS n FROM races WHERE name = 'Gnome'", 15),
        ("SELECT maxint AS n FROM races WHERE name = 'Gnome'", 120),
        ("SELECT exp AS n FROM races WHERE name = 'Human'", 5),
        (
            &format!("SELECT count(*) AS n FROM race_abilities WHERE race = {gnome}"),
            1,
        ),
        (
            &format!(
                "SELECT count(*) AS n FROM web_origins WHERE kind = 'race' AND \"key\" = '{gnome}' AND new = 1"
            ),
            1,
        ),
    ] {
        assert_eq!(int(&db, sql).await, is, "{sql}");
    }
    db.close().await;

    // the live world is as it was
    let live = Db::open(w.db.url()).await.unwrap();
    assert_eq!(int(&live, "SELECT count(*) AS n FROM races").await, 1);
    live.close().await;
}
