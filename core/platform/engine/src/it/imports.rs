//! A list from a file: what the person matched, what the rows become, and the rows to put right.

use super::{Harness, member_event, org_event, sso};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

struct World {
    h: Harness,
    asha: String,
    ravi: String,
}

async fn world(def: &str, portal: &str) -> World {
    let h = Harness::new(def, true, true).await;
    h.send(org_event("acme", 1, "Acme")).await;
    for (email, role) in [("asha@acme.com", "owner"), ("ravi@acme.com", "member")] {
        h.send(member_event("acme", email, role, &[portal], 1))
            .await;
    }
    World {
        h,
        asha: sso("asha@acme.com", false),
        ravi: sso("ravi@acme.com", false),
    }
}

impl World {
    async fn send(&self, who: &str, req: Request<Body>) -> (StatusCode, Vec<u8>) {
        let (mut head, body) = req.into_parts();
        let cookie = format!("dashapp_sso={who}");
        head.headers.insert("cookie", cookie.parse().unwrap());
        head.headers
            .insert("x-portal-request", "1".parse().unwrap());
        let req = Request::from_parts(head, body);
        let res = self.h.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    }

    async fn get(&self, who: &str, path: &str) -> (StatusCode, Vec<u8>) {
        let req = Request::get(format!("/api/o/acme/{path}"));
        self.send(who, req.body(Body::empty()).unwrap()).await
    }

    async fn json(&self, who: &str, path: &str) -> Value {
        serde_json::from_slice(&self.get(who, path).await.1).unwrap_or_default()
    }

    async fn import(&self, who: &str, module: &str, csv: &str, how: &Value) -> (StatusCode, Value) {
        let part = "--b\r\nContent-Disposition: form-data; name=";
        let body = format!(
            "{part}\"how\"\r\n\r\n{how}\r\n{part}\"file\"; filename=\"people.csv\"\r\n\r\n{csv}\r\n--b--\r\n"
        );
        let req = Request::post(format!("/api/o/acme/m/{module}/import"))
            .header("content-type", "multipart/form-data; boundary=b");
        let (s, bytes) = self.send(who, req.body(Body::from(body)).unwrap()).await;
        (s, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    /// Imports the file to its end: the job after it ran.
    async fn done(&self, who: &str, module: &str, csv: &str, how: &Value) -> Value {
        let (s, job) = self.import(who, module, csv, how).await;
        assert_eq!(s, StatusCode::CREATED, "{job}");
        self.h.run_jobs().await;
        self.json(who, &format!("jobs/{}", job["id"].as_str().unwrap()))
            .await
    }
}

#[tokio::test]
async fn a_file_makes_and_changes_records_and_gives_back_the_rows_to_fix() {
    let w = world(crate::testdata::LINKED, "hr").await;
    let teams = json!({ "mode": "create", "columns": { "0": "name" } });
    let made = w.done(&w.asha, "teams", "Name\nSales\nOps\n", &teams).await;
    assert_eq!(
        (&made["label"], &made["succeeded"], &made["status"]),
        (&json!("Import 2 teams"), &json!(2), &json!("completed"))
    );

    let columns = json!({ "0": "name", "1": "email", "2": "team", "3": "status" });
    let how = |mode: &str| json!({ "mode": mode, "by": "email", "columns": columns });
    let mut csv = "Name,Mail,Team,State\n".to_owned();
    for i in 0..26 {
        csv.push_str(&format!("P{i:02},p{i:02}@acme.com,sales,Active\n"));
    }
    csv.push_str("Mia,mia@acme.com,Nobody,Active\n,no-name@acme.com,Ops,\n");
    let job = w.done(&w.asha, "employees", &csv, &how("both")).await;
    assert_eq!(
        (&job["succeeded"], &job["failed"], &job["total"]),
        (&json!(26), &json!(2), &json!(28))
    );
    let why: Vec<&str> = job["failures"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["message"].as_str().unwrap())
        .collect();
    assert_eq!(
        why,
        ["Team: There is no team “Nobody”.", "Name is required."]
    );
    assert_eq!(job["failures"][0]["id"], "Row 28");

    // The rows to fix, for whoever imported them.
    let failed = format!("jobs/{}/failed-rows", job["id"].as_str().unwrap());
    let (s, file) = w.get(&w.asha, &failed).await;
    let file = String::from_utf8(file).unwrap();
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        file.trim_start_matches('\u{feff}')
            .lines()
            .collect::<Vec<_>>(),
        [
            "Name,Mail,Team,State,Problem",
            "Mia,mia@acme.com,Nobody,Active,Team: There is no team “Nobody”.",
            ",no-name@acme.com,Ops,,Name is required.",
        ]
    );
    assert_eq!(w.get(&w.ravi, &failed).await.0, StatusCode::NOT_FOUND);

    // Once the team is there, running it again takes only what was left.
    w.done(&w.asha, "teams", "Name\nNobody\n", &teams).await;
    let again = format!("/api/o/acme/jobs/{}/retry", job["id"].as_str().unwrap());
    let (s, again) =
        w.h.call(Method::POST, &again, Some(json!({})), Some(&w.asha))
            .await;
    assert_eq!(s, StatusCode::CREATED, "{again}");
    w.h.run_jobs().await;
    let again = w
        .json(&w.asha, &format!("jobs/{}", again["id"].as_str().unwrap()))
        .await;
    assert_eq!(
        (&again["succeeded"], &again["failed"]),
        (&json!(1), &json!(1))
    );
    assert_eq!(w.json(&w.asha, "m/employees").await["total"], 27);

    // The same people again: who is here changes, an empty cell and the same words change nothing.
    let csv = "Name,Mail,Team,State\nPia,P00@acme.com,,\nP01,p01@acme.com,Sales,Active\nNew,new@acme.com,Ops,\n";
    let job = w.done(&w.asha, "employees", csv, &how("update")).await;
    assert_eq!(
        (&job["succeeded"], &job["stats"], &job["failed"]),
        (&json!(1), &json!({ "skipped": 1 }), &json!(1))
    );
    assert_eq!(
        job["failures"][0]["message"],
        "There is no employee with this Email."
    );
    let pia = w.json(&w.asha, "m/employees?q=Pia").await;
    assert_eq!(pia["items"][0]["values"]["status"], "active");
    let job = w.done(&w.asha, "employees", csv, &how("create")).await;
    assert_eq!(
        (&job["succeeded"], &job["stats"]),
        (&json!(1), &json!({ "skipped": 2 }))
    );
    w.h.drop().await;
}

#[tokio::test]
async fn a_file_that_does_not_fit_the_list_is_refused_before_it_starts() {
    let w = world(crate::testdata::LINKED, "hr").await;
    let csv = "Name,Mail,Team\nMia,mia@acme.com,Sales\n";
    let all = json!({ "0": "name", "1": "email", "2": "team" });
    for (how, why) in [
        (json!("x"), "Say in the part how"),
        (
            json!({ "mode": "create", "columns": {} }),
            "Match a column to Name",
        ),
        (
            json!({ "mode": "create", "columns": { "0": "name" } }),
            "Match a column to Email",
        ),
        (
            json!({ "mode": "create", "columns": { "0": "documents" } }),
            "cannot fill documents",
        ),
        (
            json!({ "mode": "create", "columns": { "0": "name", "1": "name" } }),
            "Match one column",
        ),
        (
            json!({ "mode": "create", "columns": { "9": "name" } }),
            "Match one column",
        ),
        (
            json!({ "mode": "update", "columns": all }),
            "Choose the field",
        ),
        (
            json!({ "mode": "update", "by": "team", "columns": all }),
            "needs a column",
        ),
        (
            json!({ "mode": "update", "by": "email", "columns": { "0": "name" } }),
            "needs a column",
        ),
        (
            json!({ "mode": "update", "by": "", "columns": {} }),
            "Choose the field",
        ),
    ] {
        let (s, said) = w.import(&w.asha, "employees", csv, &how).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{how}");
        assert!(said["error"].as_str().unwrap().contains(why), "{said}");
    }
    let how = json!({ "mode": "create", "columns": { "0": "name" } });
    let (s, said) = w.import(&w.asha, "teams", "Name\n", &how).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{said}");

    let (s, sample) = w.get(&w.asha, "m/employees/import-sample").await;
    let sheet = crate::sheets::read(&sample, "sample.xlsx").unwrap();
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        sheet.headers,
        ["Name", "Email", "Status", "Team", "Manager"]
    );
    assert_eq!(sheet.rows[0][2], "Active");
    w.h.drop().await;
}

#[tokio::test]
async fn a_member_imports_only_their_own_records() {
    let w = world(crate::testdata::OWNED, "employee").await;
    let how = json!({ "mode": "both", "by": "title", "columns": { "0": "title", "1": "amount" } });
    let title = "Title,Amount\nTaxi,\"1,200\"\n";
    let job = w.done(&w.ravi, "claims", title, &how).await;
    assert_eq!(job["succeeded"], 1, "{job}");
    let mine = w.json(&w.ravi, "m/claims").await;
    assert_eq!(
        mine["items"][0]["values"],
        json!({ "title": "Taxi", "employee": "ravi@acme.com", "amount": 1200.0 })
    );
    w.h.drop().await;
}
