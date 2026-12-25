//! The server tools over HTTP. Most tests put a small script in docker's place. With `SERVER_TOOLS_TEST_DOCKER=1` one more
//! test works on two throwaway MongoDB containers that it starts and removes itself; it never touches any other.

use crate::settings::{self, Settings};
use crate::store::{Backup, Job, Store, now};
use crate::work::{Shared, Tools};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const TOKEN: &str = "a-token-of-twenty-four-characters";
const WHY: &str = "testing the tools";

struct World {
    tools: Shared,
    base: String,
    dir: PathBuf,
    http: reqwest::Client,
}

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("server-tools-{}", crate::store::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn settings_in(dir: &Path, docker: &str, more: &[(&str, &str)]) -> Settings {
    let store = dir.join("store").display().to_string();
    let pairs = [
        ("SERVER_TOOLS_TOKEN", TOKEN),
        ("DOCKER", docker),
        ("STORE_DIR", &store),
        ("SPARE_MB", "1"),
    ];
    settings::from(|k| {
        more.iter()
            .chain(&pairs)
            .find(|p| p.0 == k)
            .map(|p| p.1.to_owned())
    })
    .unwrap()
}

impl World {
    async fn open(dir: PathBuf, docker: &str, more: &[(&str, &str)]) -> Self {
        let tools = Arc::new(Tools::new(settings_in(&dir, docker, more)).unwrap());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let app = crate::http::router(tools.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        Self {
            tools,
            base,
            dir,
            http,
        }
    }

    fn ask(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(TOKEN)
            .header("x-internal-actor", "Root@dashapp.cloud")
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let r = self.ask(Method::GET, path).send().await.unwrap();
        (r.status(), r.json().await.unwrap_or_default())
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let r = self
            .ask(Method::POST, path)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status(), r.json().await.unwrap_or_default())
    }

    /// Waits for the job to end and answers it.
    async fn ended(&self) -> Job {
        for _ in 0..1200 {
            if self.tools.current().is_none() {
                return self.tools.store.jobs().remove(0);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the job did not end: {:?}", self.tools.current());
    }

    async fn send_file(&self, name: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let source = self.tools.settings.databases[0].clone();
        let (s, up) = self
            .post(
                "/uploads",
                json!({ "source": source, "size": bytes.len(), "reason": WHY }),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{up}");
        let id = up["id"].as_str().unwrap();
        let half = bytes.len() / 2;
        for (at, part) in [
            (0, &bytes[..half]),
            (0, &bytes[..half]),
            (half, &bytes[half..]),
        ] {
            let r = self
                .ask(Method::POST, &format!("/uploads/{id}?at={at}"))
                .body(part.to_vec())
                .send()
                .await
                .unwrap();
            assert_eq!(r.status(), StatusCode::OK);
        }
        self.post(
            &format!("/uploads/{id}/finish"),
            json!({ "source": source, "name": name, "size": bytes.len(), "reason": WHY }),
        )
        .await
    }
}

/// `docker` on this machine, with the output as text.
async fn docker(args: &[&str]) -> String {
    let out = tokio::process::Command::new("docker")
        .args(args)
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "docker {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Runs a script in the shell of a test container.
async fn shell(id: &str, script: &str) -> String {
    let line = format!("mongosh --quiet {} --eval \"$1\"", crate::docker::SIGN_IN);
    docker(&["exec", id, "sh", "-c", &line, "sh", script]).await
}

const SEED: &str = r#"
const d = db.getSiblingDB('portal_crm');
d.leads.insertMany([1, 2, 3].map((n) => ({ _id: `lead-olga-${n}`, orgId: 'acme', module: 'leads', at: new Date(0), views: Long(5), rate: Double(5),
  values: { name: 'Olga Petrova', email: 'olga@acme.com', phone: '+91 98765 43210', status: 'won', birthday: '1990-04-02', due: '2026-12-24',
    notes: 'Call Olga about the flat', site: 'https://olga.example.com/x', lat: 12.97, tags: ['vip', 'Olga'], 'olga@acme.com': 1, 'by phone 98765': 2 },
  photo: BinData(0, 'aGVsbG8='), apiToken: 'dtk_live_1', geo: { type: 'Point', coordinates: [77.5, 12.9] } })));
d.leads.createIndex({ 'values.status': 1 }, { name: 'by_status' });
d.getCollection('_outbox').insertOne({ to: 'olga@acme.com' });
db.getSiblingDB('portal_hr').people.insertOne({ _id: 1, name: 'Olga' });
db.getSiblingDB('admin').createUser({ user: 'crm', pwd: 'x', roles: [{ role: 'readWrite', db: 'portal_crm' }] });
print('ok');"#;

#[tokio::test]
async fn on_real_containers_a_backup_comes_back_and_a_copy_is_masked() {
    if std::env::var("SERVER_TOOLS_TEST_DOCKER").is_err() {
        eprintln!("SERVER_TOOLS_TEST_DOCKER is not set: the test on real containers is left out");
        return;
    }
    let tag = format!("st{:08x}", rand::random::<u32>());
    let run = |service: &str, role: &str| {
        let (project, service) = (
            format!("com.docker.compose.project={tag}"),
            format!("com.docker.compose.service={service}"),
        );
        let role = format!("dashapp.role={role}");
        async move {
            docker(&[
                "run",
                "-d",
                "--tmpfs",
                "/data/db",
                "--label",
                &project,
                "--label",
                &service,
                "--label",
                &role,
                "-e",
                "MONGO_INITDB_ROOT_USERNAME=root",
                "-e",
                "MONGO_INITDB_ROOT_PASSWORD=p\"w $x",
                "mongo:8",
                "--wiredTigerCacheSizeGB",
                "0.25",
            ])
            .await
        }
    };
    let (live, staging, portal) = tokio::join!(
        run("live", "production"),
        run("staging", "staging-database"),
        run("portal-crm", "portal")
    );
    for id in [&live, &staging] {
        for turn in 0.. {
            assert!(turn < 120, "MongoDB did not start");
            tokio::time::sleep(Duration::from_millis(500)).await;
            // The image starts MongoDB once to make its user, and then for good.
            let out = tokio::process::Command::new("docker")
                .args(["logs", id])
                .output()
                .await
                .unwrap();
            let log = String::from_utf8_lossy(&out.stdout).into_owned();
            if log
                .split_once("MongoDB init process complete")
                .is_some_and(|(_, l)| l.contains("Waiting for connections"))
            {
                break;
            }
        }
    }
    assert_eq!(shell(&live, SEED).await, "ok");
    shell(&staging, "db.getSiblingDB('portal_crm').leads.insertOne({ _id: 'old' }); db.getSiblingDB('portal_crm').leads.createIndex({ orgId: 1 }, { name: 'kept' })").await;

    let to = format!("{tag}/staging");
    let w = World::open(
        folder(),
        "docker",
        &[
            ("PROJECT", &tag),
            ("DATABASES", "live"),
            ("STAGING_DATABASE", &to),
        ],
    )
    .await;
    let (_, s) = w.get("/status").await;
    assert_eq!(s["staging"]["ready"], true, "{s}");
    let (_, d) = w.get("/databases/live").await;
    assert_eq!(d["databases"].as_array().unwrap().len(), 2, "{d}");

    // A backup, and what it holds.
    let (s, r) = w
        .post("/backups", json!({ "source": "live", "reason": WHY }))
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = w
        .post("/backups", json!({ "source": "live", "reason": WHY }))
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "one at a time");
    let job = w.ended().await;
    assert_eq!((job.status.as_str(), job.error.as_str()), ("completed", ""));
    let b = w.tools.store.backup(&job.backup).unwrap();
    let held: Vec<_> = b
        .databases
        .iter()
        .map(|h| (h.name.as_str(), h.collections, h.documents))
        .collect();
    assert_eq!(held, [("portal_crm", 2, 4), ("portal_hr", 1, 1)]);

    // The file goes out and comes in again.
    let file = w
        .ask(Method::GET, &format!("/backups/{}/file", b.id))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(file.len() as u64, b.bytes);
    let (s, up) = w.send_file("from \"home\".gz", &file).await;
    assert_eq!(s, StatusCode::OK, "{up}");
    assert_eq!(
        (&up["backup"]["name"], &up["backup"]["sha256"]),
        (&json!("from home.gz"), &json!(b.sha256))
    );
    assert_eq!(up["backup"]["databases"][0]["collections"], 2);
    for junk in [
        b"not a backup at all".to_vec(),
        file[..file.len() / 2].to_vec(),
    ] {
        let (s, r) = w.send_file("junk", &junk).await;
        assert_eq!(s, StatusCode::CONFLICT, "{r}");
    }

    // Harm, then one database put back: the other one stays as it is now.
    shell(&live, "const c = db.getSiblingDB('portal_crm'); c.leads.deleteMany({}); c.later.insertOne({}); db.getSiblingDB('portal_hr').people.insertOne({ _id: 2 })").await;
    let (s, r) = w
        .post(
            &format!("/backups/{}/restore", b.id),
            json!({ "databases": ["portal_crm"], "confirm": "portal_crm", "reason": WHY }),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let job = w.ended().await;
    assert_eq!((job.status.as_str(), job.error.as_str()), ("completed", ""));
    assert_eq!((job.done, job.documents), (2, 4));
    assert_eq!(job.stopped, ["portal-crm"]);
    let now = shell(&live, "const c = db.getSiblingDB('portal_crm'); print([c.leads.countDocuments(), c.later.countDocuments(), db.getSiblingDB('portal_hr').people.countDocuments(), c.leads.getIndexes().length, db.getSiblingDB('admin').getUser('crm') !== null].join())").await;
    assert_eq!(now, "3,0,2,2,true");
    assert_eq!(
        w.tools.store.backup(&job.backup).unwrap().kind,
        "before-restore"
    );

    // The copy for staging holds nothing of anybody.
    let (s, r) = w.post("/clone", json!({ "databases": ["portal_crm"], "known": ["won", "leads", "vip", "name"], "confirm": "replace staging", "reason": WHY })).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let job = w.ended().await;
    assert_eq!((job.status.as_str(), job.error.as_str()), ("completed", ""));
    let text = shell(&staging, "const c = db.getSiblingDB('portal_crm'); print(EJSON.stringify({ all: c.leads.find({}, {}, { promoteValues: false }).toArray(), names: c.getCollectionNames(), kept: c.leads.getIndexes().map((i) => i.name) }, { relaxed: false }))").await;
    for secret in [
        "lga", "acme.com", "98765", "1990", "aGVsbG8", "dtk_live", "77.5", "12.9", "_outbox",
        "flat",
    ] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
    let v: Value = serde_json::from_str(&text).unwrap();
    let one = &v["all"][0];
    assert_eq!(v["all"].as_array().unwrap().len(), 3);
    assert_eq!(
        (
            &one["orgId"],
            &one["values"]["status"],
            &one["values"]["due"]
        ),
        (&json!("acme"), &json!("won"), &json!("2026-12-24"))
    );
    assert_eq!(
        (&one["views"]["$numberLong"], &one["rate"]["$numberDouble"]),
        (&json!("5"), &json!("5.0"))
    );
    assert_eq!(one["values"]["email"], v["all"][1]["values"]["email"]);
    assert!(
        one["values"]["email"]
            .as_str()
            .unwrap()
            .ends_with("@example.invalid")
    );
    assert_eq!(v["kept"], json!(["_id_", "kept"]));

    docker(&["rm", "-f", "-v", &live, &staging, &portal]).await;
    std::fs::remove_dir_all(&w.dir).unwrap();
}

/// A docker that knows a few containers and does what the files in its folder say.
const PRETEND: &str = r##"#!/bin/sh
D=$(dirname "$0"); echo "$*" | head -n 1 >> "$D/calls"
case "$1" in
  ps)
    case "$*" in
      *service=gone*) ;;
      *service=broken*) echo "no docker here" >&2; exit 1 ;;
      *label=dashapp.role*) cat "$D/labelled" 2>/dev/null || true ;;
      *service=*) echo "$*" | sed 's/.*service=\([a-z-]*\).*/id-\1/' ;;
      *) printf 'id-mongo\nid-portal-crm\n' ;;
    esac ;;
  inspect)
    case "$*" in
      *Running*) [ -f "$D/down-$4" ] && echo false || echo true ;;
      *) echo '[{"Id":"id-portal-crm","RestartCount":1,"State":{"Status":"running","Running":true},"Config":{"Image":"crm","Labels":{"com.docker.compose.service":"portal-crm"}}},
          {"Id":"id-mongo","State":{"Status":"exited","Running":false,"ExitCode":1},"Config":{"Image":"mongo:8","Labels":{"com.docker.compose.service":"mongo"}}}]' ;;
    esac ;;
  stats) echo '{"ID":"id-portal-crm","CPUPerc":"1.50%","MemPerc":"20%","MemUsage":"10MiB / 50MiB","NetIO":"1kB / 2kB","PIDs":"7"}' ;;
  logs) echo '2026-01-01T00:00:02Z second mail olga@acme.com'; echo '2026-01-01T00:00:01Z first' >&2 ;;
  start|stop|restart) [ -f "$D/fail-$1" ] && { echo "cannot $1" >&2; exit 1; }; exit 0 ;;
  image) [ -f "$D/no-image" ] && { echo "No such image" >&2; exit 1; }; echo sha256:builder ;;
  pull) [ -f "$D/fail-pull" ] && { echo "denied" >&2; exit 1; }; rm -f "$D/no-image" ;;
  rm) touch "$D/removed" ;;
  run)
    for a in "$@"; do case "$a" in *:/out) out=${a%:/out} ;; APP_VERSION=*) v=${a#*=} ;; APP_KIND=*) k=${a#*=} ;; esac; done
    echo "> Task :composeApp for $k, password=hunter2"
    if [ -f "$D/slow-build" ]; then rm -f "$D/removed"; touch "$D/building"; while [ ! -f "$D/removed" ]; do sleep 0.05; done; exit 137; fi
    [ -f "$D/fail-$k" ] && { printf '* What went wrong:\nNo room for %s\n\n* Try:\nx\n' "$k"; exit 1; }
    [ -f "$D/no-apk" ] || printf 'PK%s %s' "$k" "$v" > "$out/app.apk" ;;
  version) [ -f "$D/fail-version" ] && { echo "token=abc is wrong" >&2; exit 1; }; echo 'Docker 29' ;;
  exec)
    case "$*" in
      *mongodump*)
        [ -f "$D/slow" ] && sleep 1
        [ -f "$D/fail-dump" ] && { echo "Failed: no room" >&2; exit 1; }
        [ -f "$D/empty" ] || echo 'done dumping `portal_crm.leads` (3 documents)' >&2
        echo data | gzip ;;
      *--dryRun*)
        cat > /dev/null; [ -f "$D/fail-look" ] && { echo "Failed: not mine" >&2; exit 1; }
        [ -f "$D/empty" ] || echo 'archive prelude `portal_crm.leads`' >&2 ;;
      *mongorestore*)
        cat > /dev/null; [ -f "$D/fail-restore" ] && { echo "Failed: duplicate" >&2; exit 1; }
        echo 'finished restoring `portal_crm.leads` (3 documents, 0 failures)' >&2 ;;
      *mongoimport*) [ -f "$D/fail-import" ] && { echo "Failed: refused" >&2; exit 1; }; cat >> "$D/imported" ;;
      *listDatabases*) [ -f "$D/fail-list" ] && { echo "no" >&2; exit 1; }; echo '[{"name":"admin","bytes":1},{"name":"portal_crm","bytes":9}]' ;;
      *KNOWN*) printf '#collection "leads"\n{"_id":1}\n#skip "_outbox"\n#collection "people"\n{"_id":2}\n'; [ -f "$D/cut" ] || echo '#end' ;;
      *dropDatabase*) [ -f "$D/fail-drop" ] && { echo "not allowed" >&2; exit 1; }; exit 0 ;;
      *deleteMany*) [ -f "$D/fail-empty" ] && { echo "not allowed" >&2; exit 1; }; exit 0 ;;
      *list_queues*) echo 'crm 0 1' ;;
    esac ;;
esac
"##;

impl World {
    async fn pretend() -> Self {
        Self::pretend_with(&[]).await
    }

    async fn pretend_with(more: &[(&str, &str)]) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = folder();
        let program = dir.join("docker");
        std::fs::write(&program, PRETEND).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut all = more.to_vec();
        all.extend([("DATABASES", "mongo"), ("STAGING_DATABASE", "staging/db")]);
        Self::open(dir.clone(), &program.display().to_string(), &all).await
    }

    fn flag(&self, name: &str, on: bool) {
        let path = self.dir.join(name);
        if on {
            std::fs::write(path, "id-db").unwrap();
        } else {
            std::fs::remove_file(path).unwrap();
        }
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default()
    }

    async fn backed_up(&self) -> Backup {
        let (s, r) = self
            .post("/backups", json!({ "source": "mongo", "reason": WHY }))
            .await;
        assert_eq!(s, StatusCode::OK, "{r}");
        let job = self.ended().await;
        assert_eq!(job.error, "");
        self.tools.store.backup(&job.backup).unwrap()
    }
}

#[tokio::test]
async fn nobody_gets_in_without_the_token_and_a_name() {
    let w = World::pretend().await;
    let plain = |auth: &str, who: Option<&str>| {
        let mut r = w.http.get(format!("{}/status", w.base)).bearer_auth(auth);
        if let Some(who) = who {
            r = r.header("x-internal-actor", who);
        }
        r.send()
    };
    for (auth, who) in [
        ("wrong", Some("a@b.co")),
        (TOKEN, None),
        (TOKEN, Some("somebody")),
    ] {
        assert_eq!(
            plain(auth, who).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        w.http
            .get(format!("{}/health", w.base))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert!(crate::healthy(w.base.rsplit(':').next().unwrap().parse().unwrap()).await);
    assert!(!crate::healthy(1).await);
    // Every change says why.
    for path in [
        "/backups",
        "/backups/prune",
        "/uploads",
        "/containers/portal-crm/restart",
        "/commands/old-images",
        "/installers/tidy",
        "/installers/build",
        "/installers/stop",
    ] {
        let (s, r) = w
            .post(
                path,
                json!({ "source": "mongo", "keep": 1, "size": 1, "reason": " " }),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{path} {r}");
    }
    assert!(w.tools.store.trail(10).is_empty());
}

#[tokio::test]
async fn backups_are_taken_listed_sent_and_deleted() {
    let w = World::pretend().await;
    let b = w.backed_up().await;
    assert_eq!(
        (b.kind.as_str(), b.by.as_str(), b.databases[0].documents),
        ("manual", "root@dashapp.cloud", 3)
    );
    let (_, r) = w.get("/backups").await;
    assert_eq!(
        (&r["backups"][0]["file"], &r["job"]),
        (&json!(true), &Value::Null)
    );
    let file = w
        .ask(Method::GET, &format!("/backups/{}/file", b.id))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(file.len() as u64, b.bytes);

    let (s, up) = w.send_file("a/b.gz", &file).await;
    assert_eq!(
        (s, &up["backup"]["name"]),
        (StatusCode::OK, &json!("ab.gz"))
    );
    for (flag, why) in [
        ("fail-look", "not a MongoDB backup"),
        ("empty", "holds no database"),
    ] {
        w.flag(flag, true);
        let (s, r) = w.send_file("x", &file).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert!(r["error"].as_str().unwrap().contains(why), "{r}");
        w.flag(flag, false);
    }
    let (_, r) = w.send_file("x", b"junk").await;
    assert!(r["error"].as_str().unwrap().contains("not a whole backup"));

    // Pieces that do not fit, uploads that are over, databases that are not there.
    let (_, up) = w
        .post(
            "/uploads",
            json!({ "source": "mongo", "size": 9, "reason": WHY }),
        )
        .await;
    let id = up["id"].as_str().unwrap();
    for (at, body, status) in [("5", "abc", 409), ("0", "", 409)] {
        let r = w
            .ask(Method::POST, &format!("/uploads/{id}?at={at}"))
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), status);
    }
    let done = json!({ "source": "mongo", "name": "x", "size": 9, "reason": WHY });
    let (_, r) = w.post(&format!("/uploads/{id}/finish"), done.clone()).await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("did not arrive whole")
    );
    assert_eq!(
        w.post("/uploads/..%2Fx/finish", done).await.0,
        StatusCode::NOT_FOUND
    );
    let r = w
        .ask(Method::POST, &format!("/uploads/{}?at=0", b.id))
        .body("abc")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        w.post(
            "/uploads",
            json!({ "source": "other", "size": 9, "reason": WHY })
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.post(
            "/uploads",
            json!({ "source": "mongo", "size": u64::MAX, "reason": WHY })
        )
        .await
        .0,
        StatusCode::CONFLICT
    );

    let path = format!("/backups/{}/delete", b.id);
    assert_eq!(
        w.post(&path, json!({ "reason": WHY })).await.0,
        StatusCode::OK
    );
    assert_eq!(
        w.post(&path, json!({ "reason": WHY })).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.get(&format!("/backups/{}/file", b.id)).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, r) = w.get("/audit").await;
    let actions: Vec<&str> = r["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions[0], "delete-backup");
    assert!(
        actions.contains(&"download-backup") && actions.contains(&"upload-backup"),
        "{actions:?}"
    );
}

#[tokio::test]
async fn a_backup_that_fails_says_why_and_old_ones_go() {
    let w = World::pretend().await;
    for (flag, why) in [
        ("fail-dump", "no room"),
        ("empty", "nothing to back up"),
        ("down-id-mongo", "not running"),
    ] {
        w.flag(flag, true);
        w.post("/backups", json!({ "source": "mongo", "reason": WHY }))
            .await;
        let job = w.ended().await;
        assert!(
            job.status == "failed" && job.error.contains(why),
            "{}",
            job.error
        );
        w.flag(flag, false);
    }
    assert!(
        w.tools
            .store
            .backups()
            .iter()
            .all(|b| b.status == "failed" && !b.file)
    );
    assert_eq!(
        std::fs::read_dir(w.dir.join("store/parts"))
            .unwrap()
            .count(),
        0
    );
    let (_, r) = w
        .post("/backups", json!({ "source": "rabbitmq", "reason": WHY }))
        .await;
    assert!(r["error"].as_str().unwrap().contains("no such database"));

    for _ in 0..3 {
        w.post(
            "/backups",
            json!({ "source": "mongo", "kind": "scheduled", "reason": WHY }),
        )
        .await;
        w.ended().await;
    }
    let (_, r) = w
        .post("/backups/prune", json!({ "keep": 1, "reason": WHY }))
        .await;
    assert_eq!(r["deleted"].as_array().unwrap().len(), 2);
    let (_, r) = w
        .post("/backups/prune", json!({ "keep": 1, "reason": WHY }))
        .await;
    assert_eq!(r["deleted"], json!([]));

    let full = World::pretend_with(&[("SPARE_MB", "99999999999")]).await;
    full.post("/backups", json!({ "source": "mongo", "reason": WHY }))
        .await;
    assert!(
        full.ended()
            .await
            .error
            .contains("Delete old backups first")
    );
}

#[tokio::test]
async fn a_restore_is_confirmed_saved_first_and_starts_the_portals_again() {
    let w = World::pretend().await;
    let b = w.backed_up().await;
    let path = format!("/backups/{}/restore", b.id);
    let ask = |databases: Value, confirm: &str| json!({ "databases": databases, "confirm": confirm, "reason": WHY });
    for (body, why) in [
        (ask(json!([]), ""), "at least one"),
        (ask(json!(["portal_hr"]), "portal_hr"), "not in this backup"),
        (ask(json!(["admin"]), "admin"), "not in this backup"),
        (ask(json!(["portal_crm"]), "crm"), "Type \"portal_crm\""),
    ] {
        let (s, r) = w.post(&path, body).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert!(r["error"].as_str().unwrap().contains(why), "{r}");
    }
    let good = ask(json!(["portal_crm"]), "portal_crm");
    assert_eq!(
        w.post("/backups/1700000000000-00000000/restore", good.clone())
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    assert_eq!(w.post(&path, good.clone()).await.0, StatusCode::OK);
    let job = w.ended().await;
    assert_eq!(
        (job.status.as_str(), job.done, job.documents),
        ("completed", 1, 3)
    );
    let calls = w.calls();
    let at = |what: &str| {
        calls
            .rfind(what)
            .unwrap_or_else(|| panic!("{what} in {calls}"))
    };
    assert!(
        at("mongodump") < at("stop id-portal-crm") && at("stop id-portal-crm") < at("dropDatabase")
    );
    assert!(
        at("dropDatabase") < at("--drop --stopOnError")
            && at("--drop --stopOnError") < at("start id-portal-crm")
    );

    for (flag, why) in [
        ("fail-restore", "duplicate"),
        ("fail-drop", "not allowed"),
        ("fail-stop", "cannot stop"),
        ("fail-start", "did not start: portal-crm"),
    ] {
        w.flag(flag, true);
        w.post(&path, good.clone()).await;
        let job = w.ended().await;
        assert!(
            job.status == "failed" && job.error.contains(why),
            "{}",
            job.error
        );
        if flag != "fail-start" {
            assert!(job.error.contains(&job.backup) && !job.backup.is_empty());
        }
        w.flag(flag, false);
    }
    w.flag("fail-restore", true);
    w.flag("fail-start", true);
    w.post(&path, good.clone()).await;
    let e = w.ended().await.error;
    assert!(
        e.contains("duplicate") && e.contains("did not start"),
        "{e}"
    );

    // Nothing is touched when the first backup fails, or the file is not what it was.
    w.flag("fail-dump", true);
    let before = w.calls().matches("dropDatabase").count();
    w.post(&path, good.clone()).await;
    assert!(w.ended().await.error.contains("nothing was touched"));
    std::fs::write(w.tools.store.archive(&b.id), "other").unwrap();
    w.post(&path, good.clone()).await;
    assert!(w.ended().await.error.contains("Nothing was touched"));
    assert_eq!(w.calls().matches("dropDatabase").count(), before);
    std::fs::remove_file(w.tools.store.archive(&b.id)).unwrap();
    let (_, r) = w.post(&path, good).await;
    assert!(r["error"].as_str().unwrap().contains("no file"));
}

#[tokio::test]
async fn staging_is_filled_only_when_the_server_says_what_it_is() {
    let w = World::pretend().await;
    let body = json!({ "databases": ["portal_crm"], "confirm": "replace staging", "reason": WHY });
    let (_, s) = w.get("/status").await;
    assert!(
        s["staging"]["why"].as_str().unwrap().contains("label"),
        "{s}"
    );
    w.post("/clone", body.clone()).await;
    assert!(w.ended().await.error.contains("nothing is copied over it"));
    assert!(!w.calls().contains("deleteMany"));

    w.flag("labelled", true);
    assert_eq!(w.get("/status").await.1["staging"]["ready"], true);
    for (change, why) in [
        (json!({ "databases": [] }), "at least one"),
        (json!({ "databases": ["admin"] }), "at least one"),
        (json!({ "confirm": "yes" }), "replace staging"),
    ] {
        let mut b = body.clone();
        for (k, v) in change.as_object().unwrap() {
            b[k] = v.clone();
        }
        let (s, r) = w.post("/clone", b).await;
        assert!(
            s == StatusCode::CONFLICT && r["error"].as_str().unwrap().contains(why),
            "{r}"
        );
    }
    w.post("/clone", body.clone()).await;
    let job = w.ended().await;
    assert_eq!((job.error.as_str(), job.done, job.documents), ("", 2, 2));
    assert_eq!(
        std::fs::read_to_string(w.dir.join("imported"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    for (flag, why) in [
        ("cut", "stopped before the end"),
        ("fail-empty", "not allowed"),
        ("fail-import", "portal_crm: "),
    ] {
        w.flag(flag, true);
        w.post("/clone", body.clone()).await;
        let e = w.ended().await.error;
        assert!(e.contains(why) && e.contains("partly filled"), "{e}");
        w.flag(flag, false);
    }
    let same = World::pretend_with(&[("STAGING_DATABASE", "staging/mongo")]).await;
    same.flag("labelled", true);
    let (_, s) = same.get("/status").await;
    assert!(
        s["staging"]["why"]
            .as_str()
            .unwrap()
            .contains("production database itself"),
        "{s}"
    );

    let mut none = settings_in(&w.dir, "docker", &[]);
    none.staging = None;
    let t = Arc::new(Tools::new(none).unwrap());
    let who = crate::work::Asker {
        by: "a@b.co".into(),
        reason: WHY.into(),
    };
    assert!(
        crate::clone::target(&t)
            .await
            .unwrap_err()
            .contains("No staging")
    );
    assert!(
        crate::clone::start(&t, vec!["a".into()], vec![], "replace staging", who)
            .unwrap_err()
            .contains("No staging")
    );
}

#[tokio::test]
async fn containers_are_shown_and_switched_with_care() {
    let w = World::pretend().await;
    let (_, r) = w.get("/containers?usage=true").await;
    let all = r["containers"].as_array().unwrap();
    assert_eq!(
        (&all[0]["service"], &all[0]["guarded"], &all[0]["usage"]),
        (&json!("mongo"), &json!(true), &Value::Null)
    );
    assert_eq!(
        (&all[1]["usage"]["cpu"], &all[1]["guarded"]),
        (&json!(1.5), &json!(false))
    );
    let (_, r) = w.get("/containers").await;
    assert_eq!(r["containers"][1]["usage"], Value::Null);
    let (_, d) = w.get("/databases/mongo").await;
    assert_eq!(
        d["databases"],
        json!([{ "name": "portal_crm", "bytes": 9 }])
    );
    assert_eq!(w.get("/databases/rabbitmq").await.0, StatusCode::NOT_FOUND);
    w.flag("fail-list", true);
    assert_eq!(w.get("/databases/mongo").await.0, StatusCode::CONFLICT);

    for _ in 0..2 {
        let (_, r) = w.get("/containers/portal-crm/logs?tail=2").await;
        assert_eq!(
            r["lines"],
            json!([
                "2026-01-01T00:00:01Z first",
                "2026-01-01T00:00:02Z second mail <email>"
            ])
        );
    }
    assert_eq!(
        w.tools
            .store
            .trail(9)
            .iter()
            .filter(|l| l.action == "read-log")
            .count(),
        1
    );
    assert_eq!(
        w.get("/containers/gone/logs").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.get("/containers/broken/logs").await.1["error"],
        "no docker here"
    );

    let why = json!({ "reason": WHY });
    for action in ["stop", "start", "restart"] {
        let (s, _) = w
            .post(&format!("/containers/portal-crm/{action}"), why.clone())
            .await;
        assert_eq!(s, StatusCode::OK);
        assert!(w.calls().contains(&format!("{action} id-portal-crm")));
    }
    assert_eq!(
        w.post("/containers/mongo/restart", why.clone()).await.0,
        StatusCode::OK
    );
    for (path, status) in [
        ("mongo/stop", 409),
        ("worker-server-tools/restart", 409),
        ("portal-crm/kill", 404),
        ("gone/start", 409),
    ] {
        let (s, r) = w.post(&format!("/containers/{path}"), why.clone()).await;
        assert_eq!(s.as_u16(), status, "{path} {r}");
    }
    w.flag("slow", true);
    w.post("/backups", json!({ "source": "mongo", "reason": WHY }))
        .await;
    assert_eq!(
        w.post("/containers/portal-crm/stop", why.clone()).await.0,
        StatusCode::CONFLICT
    );
    let (_, r) = w
        .post("/backups", json!({ "source": "mongo", "reason": WHY }))
        .await;
    assert!(r["error"].as_str().unwrap().contains("A backup is running"));
    w.ended().await;
}

#[tokio::test]
async fn only_ready_commands_run() {
    let w = World::pretend().await;
    let (_, r) = w.get("/commands").await;
    let all = r["commands"].as_array().unwrap();
    assert!(
        all.iter().any(|c| c["line"] == "docker system df")
            && all
                .iter()
                .any(|c| c["line"].as_str().unwrap().starts_with("rabbitmq: "))
    );
    let none = json!({ "reason": "" });
    let (_, r) = w.post("/commands/docker-version", none.clone()).await;
    assert_eq!(
        (&r["ok"], &r["output"]),
        (&json!(true), &json!("Docker 29\n"))
    );
    w.flag("fail-version", true);
    let (_, r) = w.post("/commands/docker-version", none.clone()).await;
    assert_eq!(
        (&r["ok"], &r["output"]),
        (&json!(false), &json!("token=*** is wrong"))
    );
    assert_eq!(
        w.post("/commands/queues", none.clone()).await.1["output"],
        "crm 0 1\n"
    );
    assert_eq!(w.post("/commands/disk", none.clone()).await.1["ok"], true);
    assert_eq!(
        w.post("/commands/rm%20-rf", none).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        w.post("/commands/old-images", json!({ "reason": WHY }))
            .await
            .0,
        StatusCode::OK
    );
    assert!(w.calls().contains("image prune -af --filter until=168h"));
    assert_eq!(
        w.tools
            .store
            .trail(99)
            .iter()
            .filter(|l| l.action == "command")
            .count(),
        10
    );
}

#[tokio::test]
async fn old_installers_go_and_leave_a_note() {
    let dir = folder();
    let at = |p: &str| dir.join(p);
    let old = std::time::SystemTime::now() - Duration::from_secs(3 * 86_400);
    for (file, aged) in [
        ("tracker/1.0.2/a.exe", true),
        ("tracker/1.0.10/a.exe", true),
        ("tracker/1.0.10/a.exe.sha256", true),
        ("tracker/1.0.10/notes.txt", true),
        ("tracker/1.0.9/a.exe", true),
        ("tracker/1.0.1/a.exe", false),
        ("tracker/half.tmp", true),
        ("tracker/new.tmp", false),
        ("tracker/latest/a.exe", true),
        ("food/2.0.0/a.apk", true),
        ("food/01.0.0/a.apk", true),
        ("stranger/1.0.0/a.exe", true),
    ] {
        std::fs::create_dir_all(at(file).parent().unwrap()).unwrap();
        std::fs::write(at(file), "installer").unwrap();
        if aged {
            std::fs::File::options()
                .write(true)
                .open(at(file))
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
    }
    let w = World::pretend_with(&[("INSTALLERS_DIR", &dir.display().to_string())]).await;
    let (_, r) = w.get("/installers").await;
    assert_eq!((&r["builder"], &r["stray"]), (&json!(false), &json!(2)));
    assert_eq!(r["apps"].as_array().unwrap().len(), crate::apps::APPS.len());
    assert_eq!(
        versions(&r, "tracker"),
        ["1.0.10", "1.0.9", "1.0.2", "1.0.1"]
    );
    assert_eq!(versions(&r, "food"), ["2.0.0"]);
    let newest = &app(&r, "tracker")["versions"][0];
    assert_eq!(
        newest["files"],
        json!([{ "name": "a.exe", "bytes": 9 }]),
        "a checksum is not a file to install"
    );
    let tidy = json!({ "keep": 2, "reason": WHY });
    let (_, r) = w.post("/installers/tidy", tidy.clone()).await;
    assert_eq!(
        r,
        json!({ "removed": ["Time Tracker for computers 1.0.2"], "stray": 1, "bytes": 18 })
    );
    assert!(
        !at("tracker/1.0.2/a.exe").exists()
            && at("tracker/1.0.2/removed.json").exists()
            && at("tracker/1.0.1/a.exe").exists()
    );
    assert!(
        at("tracker/latest/a.exe").exists()
            && at("tracker/new.tmp").exists()
            && at("tracker/1.0.10/notes.txt").exists()
            && at("stranger/1.0.0/a.exe").exists()
    );
    let (_, r) = w.get("/installers").await;
    assert_eq!(
        app(&r, "tracker")["versions"][2]["removed"]["by"],
        "root@dashapp.cloud"
    );
    assert_eq!(
        w.post("/installers/tidy", tidy.clone()).await.1["removed"],
        json!([])
    );

    // A file is sent by the names of the list, and nothing else is.
    let file = |path: &'static str| w.ask(Method::GET, path).send();
    let r = file("/installers/food/2.0.0/a.apk/file").await.unwrap();
    assert_eq!(
        r.headers()["content-type"],
        "application/vnd.android.package-archive"
    );
    assert_eq!(r.text().await.unwrap(), "installer");
    let r = file("/installers/tracker/1.0.10/a.exe/file").await.unwrap();
    assert_eq!(r.headers()["content-type"], "application/octet-stream");
    for no in [
        "/installers/tracker/1.0.2/a.exe/file",
        "/installers/tracker/1.0.10/notes.txt/file",
        "/installers/tracker/latest/a.exe/file",
        "/installers/stranger/1.0.0/a.exe/file",
        "/installers/food/..%2Ftracker%2F1.0.10/a.exe/file",
        "/installers/food/2.0.0/..%2F..%2Ftracker%2F1.0.10%2Fa.exe/file",
    ] {
        assert_eq!(
            file(no).await.unwrap().status(),
            StatusCode::NOT_FOUND,
            "{no}"
        );
    }
    let trail = w.tools.store.trail(9);
    assert_eq!(
        trail.iter().filter(|l| l.action == "download-app").count(),
        2
    );

    let without = World::pretend().await;
    let (_, r) = without.get("/installers").await;
    assert_eq!(r["configured"], false);
    assert_eq!(
        without.get("/installers/food/2.0.0/a.apk/file").await.0,
        StatusCode::NOT_FOUND
    );
    for path in ["/installers/tidy", "/installers/build", "/installers/stop"] {
        assert_eq!(
            without.post(path, tidy.clone()).await.0,
            StatusCode::CONFLICT,
            "{path}"
        );
    }
}

fn app<'a>(r: &'a Value, id: &str) -> &'a Value {
    let mut all = r["apps"].as_array().unwrap().iter();
    all.find(|a| a["id"] == id).unwrap()
}

fn versions<'a>(r: &'a Value, id: &str) -> Vec<&'a str> {
    let all = app(r, id)["versions"].as_array().unwrap().iter();
    all.map(|v| v["version"].as_str().unwrap()).collect()
}

/// Tools that can build: the container's folder is the one of the test.
async fn builder(more: &[(&str, &str)]) -> (World, PathBuf) {
    let dir = folder();
    let at = dir.display().to_string();
    let mut all = vec![
        ("INSTALLERS_DIR", at.as_str()),
        ("INSTALLERS_HOST_DIR", at.as_str()),
        ("APP_BUILDER_IMAGE", "app-builder:latest"),
        ("BUILDER_MEMORY_MB", "10"),
        ("BUILDER_ROOM_MB", "1"),
    ];
    all.retain(|(k, _)| !more.iter().any(|m| m.0 == *k));
    all.extend(more);
    (World::pretend_with(&all).await, dir)
}

#[tokio::test]
async fn apps_are_built_and_kept_beside_what_the_build_said() {
    let (w, dir) = builder(&[]).await;
    w.flag("no-image", true);
    let ask =
        |apps: Value, version: &str| json!({ "apps": apps, "version": version, "reason": WHY });
    let (s, r) = w
        .post(
            "/installers/build",
            ask(json!(["food-team", "food-team"]), ""),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let job = w.ended().await;
    assert_eq!((job.error.as_str(), job.done, job.total), ("", 1, 1));
    assert_eq!(job.what, "DashApp Food Team 1.0.0");
    let kept = dir.join("food-team/1.0.0");
    assert_eq!(
        std::fs::read_to_string(kept.join("DashApp-Food-Team-1.0.0.apk")).unwrap(),
        "PKfood-team 1.0.0"
    );
    let log = std::fs::read_to_string(kept.join("build.log")).unwrap();
    assert!(log.contains("> Task") && !log.contains("hunter2"), "{log}");
    let calls = w.calls();
    let run = calls.lines().find(|l| l.starts_with("run ")).unwrap();
    for part in [
        "--memory 10m",
        "--cap-drop ALL",
        "--pull never",
        "--security-opt no-new-privileges",
        "--name dashapp-app-build",
        "-e APP_DIR=mobile",
        "-e APP_ID=cloud.dashapp.food.team",
        "-e APP_BUILD_NUMBER=1000000",
        "-v dashapp-app-build-keys:/keys",
    ] {
        assert!(run.contains(part), "{part} in {run}");
    }
    assert!(run.ends_with(" sha256:builder") && !run.contains("docker.sock"));
    assert!(calls.contains("pull --quiet app-builder:latest"));

    let (_, r) = w.get("/installers").await;
    let v = &app(&r, "food-team")["versions"][0];
    assert_eq!(
        (&v["by"], &v["sha256"].as_str().unwrap().len()),
        (&json!("root@dashapp.cloud"), &64)
    );
    assert_eq!((&r["builder"], &r["job"]), (&json!(true), &Value::Null));

    // The next one is newer by itself; an older one, or one that is there, no phone would take.
    w.post("/installers/build", ask(json!(["food-team"]), ""))
        .await;
    assert_eq!(w.ended().await.what, "DashApp Food Team 1.0.1");
    for (apps, version, why) in [
        (json!(["food-team"]), "1.0.1", "already has 1.0.1"),
        (json!(["food-team"]), "1.0", "version such as"),
        (json!(["food-team"]), "1.1000.0", "goes up to 999"),
        (json!(["food-team"]), "0.0.0", "the first one is 0.0.1"),
        (json!(["tracker"]), "", "not built on this server"),
        (json!(["../x"]), "", "not built on this server"),
    ] {
        let (s, r) = w.post("/installers/build", ask(apps, version)).await;
        assert_eq!(s, StatusCode::CONFLICT);
        assert!(r["error"].as_str().unwrap().contains(why), "{r}");
    }

    // The Client app is a project of its own; one app that fails does not hold the others.
    w.flag("fail-food", true);
    w.post("/installers/build", ask(json!([]), "2.0.0")).await;
    let job = w.ended().await;
    assert_eq!(
        (job.status.as_str(), job.done, job.total),
        ("failed", 13, 14)
    );
    assert_eq!(job.error, "DashApp Food 2.0.0: No room for food");
    assert!(
        w.calls()
            .contains("-e APP_DIR=portals/client/app -e APP_KIND= -e APP_ID= ")
    );
    assert!(dir.join("client/2.0.0/DashApp-Client-2.0.0.apk").exists());
    assert!(!dir.join("food/2.0.0").exists() && dir.join("food/.build/build.log").exists());
    let (_, r) = w.get("/installers").await;
    assert_eq!(r["last"]["error"], "DashApp Food 2.0.0: No room for food");
    w.flag("no-apk", true);
    w.post("/installers/build", ask(json!(["food-team"]), ""))
        .await;
    assert_eq!(
        w.ended().await.error,
        "DashApp Food Team 2.0.1: The build made no app."
    );
}

#[tokio::test]
async fn a_build_is_stopped_and_one_without_room_does_not_start() {
    let (w, dir) = builder(&[]).await;
    let ask = json!({ "apps": ["food", "crm"], "reason": WHY });
    w.flag("slow-build", true);
    w.post("/installers/build", ask.clone()).await;
    while !w.dir.join("building").exists() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (_, r) = w.get("/installers").await;
    assert_eq!(r["job"]["stage"], "Building DashApp Food 1.0.0 (1 of 2)");
    let (_, r) = w
        .post("/backups", json!({ "source": "mongo", "reason": WHY }))
        .await;
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("build of apps is running")
    );
    // A build does not stand in the way of restarting a portal.
    let why = json!({ "reason": WHY });
    let (s, _) = w.post("/containers/portal-crm/restart", why.clone()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        w.post("/installers/stop", why.clone()).await.0,
        StatusCode::OK
    );
    let job = w.ended().await;
    assert_eq!(job.error, "Stopped by root@dashapp.cloud.");
    assert!(!dir.join("food/1.0.0").exists() && !dir.join("crm").exists());
    assert_eq!(
        w.post("/installers/stop", why).await.0,
        StatusCode::CONFLICT
    );

    w.flag("no-image", true);
    w.flag("fail-pull", true);
    w.post("/installers/build", ask.clone()).await;
    let e = w.ended().await.error;
    assert!(e.contains("could not be fetched: denied"), "{e}");

    let (small, _) = builder(&[("BUILDER_ROOM_MB", "99999999999")]).await;
    small.post("/installers/build", ask.clone()).await;
    assert!(small.ended().await.error.contains("disk has no room"));
    let (poor, _) = builder(&[("BUILDER_MEMORY_MB", "99999999999")]).await;
    let (_, r) = poor.post("/installers/build", ask).await;
    assert!(
        r["error"].as_str().unwrap().contains("of free memory"),
        "{r}"
    );

    // A restart of the tools takes the container away that was left behind.
    let left = Job {
        id: crate::store::new_id(),
        kind: crate::builds::KIND.into(),
        status: "running".into(),
        by: "a@b.co".into(),
        ..Job::default()
    };
    poor.tools.store.keep_job(&left).unwrap();
    poor.tools.recover().await;
    assert!(poor.calls().contains("rm -f dashapp-app-build"));
}

#[tokio::test]
async fn a_restart_in_the_middle_starts_the_portals_again() {
    let w = World::pretend().await;
    let job = Job {
        id: crate::store::new_id(),
        kind: "restore".into(),
        status: "running".into(),
        by: "a@b.co".into(),
        stopped: vec!["portal-crm".into(), "gone".into()],
        started_at: now(),
        ..Job::default()
    };
    w.tools.store.keep_job(&job).unwrap();
    std::fs::write(w.tools.store.part("x"), "half").unwrap();
    w.tools.recover().await;
    let after = w.tools.store.jobs().remove(0);
    assert_eq!(after.status, "failed");
    assert!(w.calls().contains("start id-portal-crm") && !w.tools.store.part("x").exists());
    for n in 0..105 {
        w.tools
            .store
            .keep_job(&Job {
                id: format!("{n:013}-00000000"),
                started_at: n,
                ..Job::default()
            })
            .unwrap();
    }
    assert_eq!(w.tools.store.jobs().len(), 100);
    assert!(
        Store::open(Path::new("/proc/none"))
            .unwrap_err()
            .contains("cannot be used")
    );
}
