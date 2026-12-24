//! Signing by email from the first request to the signed copy, templates, requests to legal, settings and the
//! reminders.

use super::{ORG, World, sign_body, world};
use crate::routes::{MANAGERS_ONLY, OUT_FOR_SIGNATURE};
use crate::signing::{ALREADY_ANSWERED, LINK_OVER, WORDING_CHANGED};
use crate::work;
use axum::body::Body;
use axum::http::{Method, StatusCode};
use portal_engine::calendar::add_days;
use portal_engine::events::Envelope;
use portal_engine::files;
use portal_engine::records::RecordView;
use portal_engine::schedule;
use portal_engine::testing::sso;
use serde_json::{Map, Value, json};

/// The smallest PNG file a browser could send.
const PNG: &str = "data:image/png;base64,iVBORw0KGgo=";

impl World {
    pub(super) async fn all(&self, module: &str) -> Vec<RecordView> {
        self.h
            .records
            .all(ORG, module, &Map::new())
            .await
            .expect("records")
    }

    /// The emails to `to` about `kind`, oldest first: subject and body.
    pub(super) async fn emails(&self, to: &str, kind: &str) -> Vec<(String, String)> {
        let mut all = self.all("notices").await;
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        all.iter()
            .filter(|n| n.values["email"] == to && n.values["kind"] == kind)
            .map(|n| {
                let get = |k: &str| n.values[k].as_str().unwrap_or_default().to_owned();
                (get("policyTitle"), get("summary"))
            })
            .collect()
    }

    /// The token of the link in the newest email to `to` about `kind`.
    pub(super) async fn token(&self, to: &str, kind: &str) -> String {
        let all = self.emails(to, kind).await;
        let body = &all.last().expect("an email").1;
        let (_, rest) = body.split_once("/s/").expect("a link");
        rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .next()
            .unwrap()
            .to_owned()
    }

    pub(super) async fn make(&self, path: &str, body: Value) -> Value {
        let (s, r) = self
            .post(&self.nisha, &format!("/legal/{path}"), body)
            .await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
        r
    }

    pub(super) async fn contract(&self) -> String {
        let c = self
            .make(
                "contracts",
                json!({ "title": "Office lease", "counterparty": "Landlord LLP", "type": "lease", "content": "<p>Rent is <b>100</b></p>" }),
            )
            .await;
        c["id"].as_str().unwrap().to_owned()
    }

    async fn standing(&self, module: &str, id: &str) -> Value {
        let (s, v) = self
            .get(&self.nisha, &format!("/legal/{module}/{id}/signing"))
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    pub(super) async fn answer(&self, token: &str, body: Value) -> (StatusCode, Value) {
        let from = [("x-real-ip", "203.0.113.7"), ("user-agent", "Browser 1")];
        self.h
            .call_with(
                Method::POST,
                &format!("/api/signing/{token}"),
                Some(body),
                None,
                &from,
            )
            .await
    }

    pub(super) async fn download(&self, path: &str, who: Option<&str>) -> (StatusCode, Vec<u8>) {
        let res = self
            .h
            .raw(Method::GET, path, Body::empty(), None, who)
            .await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, bytes.to_vec())
    }

    /// The newest request sent to `email`.
    pub(super) async fn request(&self, email: &str) -> RecordView {
        let mut all = self.all("signature-requests").await;
        all.retain(|r| r.values["signerEmail"] == email);
        all.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        all.pop().expect("a request")
    }
}

pub(super) fn signed_answer(fingerprint: &Value) -> Value {
    json!({
        "action": "sign", "fullName": "Asha Rao", "designation": "Director", "initials": "AR",
        "method": "type", "image": PNG, "agree": true, "fingerprint": fingerprint,
    })
}

#[tokio::test]
async fn who_is_asked_to_sign_is_checked() {
    let w = world().await;
    let id = w.contract().await;
    let ask = format!("/legal/contracts/{id}/ask");
    for (people, field, message) in [
        (json!([]), "people", "Add at least one person"),
        (
            json!([{ "name": "", "email": "a@x.com" }]),
            "people.0.name",
            "Name is required",
        ),
        (
            json!([{ "name": "A", "email": "a" }]),
            "people.0.email",
            "Enter a valid email address",
        ),
        (
            json!([{ "name": "A", "email": "a@x.com" }, { "name": "B", "email": "A@x.com" }]),
            "people.1.email",
            "This person is listed twice",
        ),
    ] {
        let (s, e) = w.post(&w.nisha, &ask, json!({ "people": people })).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(e["fields"][field], message, "{e}");
    }
    let one = json!([{ "name": "A", "email": "a@x.com" }]);
    let body = json!({ "people": one, "expiresInDays": 0 });
    let (_, e) = w.post(&w.nisha, &ask, body).await;
    assert_eq!(e["fields"]["expiresInDays"], "Enter 1 to 365 days");
    let body = json!({ "people": one, "message": "x".repeat(1001) });
    let (_, e) = w.post(&w.nisha, &ask, body).await;
    assert_eq!(
        e["fields"]["message"],
        "Keep the message under 1000 characters"
    );
    let many: Vec<Value> = (0..11)
        .map(|i| json!({ "name": "A", "email": format!("a{i}@x.com") }))
        .collect();
    let (_, e) = w.post(&w.nisha, &ask, json!({ "people": many })).await;
    assert_eq!(
        e["fields"]["people"],
        "At most 10 people can sign one record"
    );
    let stranger = sso("someone@else.com", false);
    let (s, _) = w.post(&stranger, &ask, json!({ "people": one })).await;
    assert_ne!(s, StatusCode::CREATED);
    let (s, _) = w
        .post(
            &w.nisha,
            "/legal/grievances/x/ask",
            json!({ "people": one }),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn people_sign_a_contract_through_their_own_links() {
    let w = world().await;
    let id = w.contract().await;
    let ask = format!("/legal/contracts/{id}/ask");
    let people = json!([
        { "name": "Asha Rao", "email": "Asha@x.com", "designation": "Director" },
        { "name": "Ravi", "email": "ravi@x.com" },
    ]);
    let (s, r) = w
        .post(
            &w.nisha,
            &ask,
            json!({ "people": people, "message": "Before Friday please", "expiresInDays": 10 }),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!((&r["asked"], &r["skipped"]), (&json!(2), &json!(0)));
    assert_eq!(r["record"]["values"]["status"], "sent-for-signature");
    let again = json!({ "people": [{ "name": "Ravi", "email": "ravi@x.com" }] });
    let (s, e) = w.post(&w.nisha, &ask, again).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["fields"]["people.0.email"],
        "This person has already been asked"
    );

    // The wording stays as it was sent.
    let path = format!("/legal/contracts/{id}");
    let (s, e) = w.put(&w.nisha, &path, json!({ "content": "Other" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], OUT_FOR_SIGNATURE);

    let (subject, body) = w.emails("asha@x.com", "signature").await.remove(0);
    assert!(
        w.all("notices")
            .await
            .iter()
            .all(|n| n.values["secret"] == json!(n.values["kind"] == "signature")),
        "other portals never read a signing link"
    );
    assert_eq!(subject, "Please read and sign: Office lease");
    assert!(body.contains("Before Friday please"), "{body}");
    let asha = w.token("asha@x.com", "signature").await;

    // The page shows the contract and nothing internal; the first look is noted.
    let (s, page) = w.h.get(&format!("/api/t/{asha}")).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["kind"], "sign");
    let page = &page["page"];
    assert_eq!(page["paper"]["content"], "<p>Rent is <b>100</b></p>");
    assert_eq!(page["paper"]["signatures"][1]["name"], "Ravi");
    assert_eq!(page["status"], "opened");
    assert_eq!(page["methods"], json!(["draw", "type", "upload"]));
    let print = page["paper"]["fingerprint"].clone();
    let (s, pdf) = w.download(&format!("/api/signing/{asha}/pdf"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(pdf.starts_with(b"%PDF-"));
    let (s, _) = w.download(&format!("/api/signing/{asha}/file"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "nothing is attached");

    // Signing needs every field, the box, a real picture and the text that was read.
    let (s, e) = w
        .answer(&asha, json!({ "action": "sign", "fingerprint": print }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["fullName"], "Full name is required");
    let mut body = signed_answer(&print);
    body["agree"] = json!(false);
    let (_, e) = w.answer(&asha, body.clone()).await;
    assert_eq!(e["fields"]["agree"], "Tick the box to sign");
    body["agree"] = json!(true);
    body["image"] = json!("SGVsbG8=");
    let (_, e) = w.answer(&asha, body).await;
    assert_eq!(e["fields"]["signature"], "Use a JPEG or PNG image");
    let (s, e) = w.answer(&asha, signed_answer(&json!("old"))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], WORDING_CHANGED);

    let (s, r) = w.answer(&asha, signed_answer(&print)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["status"], "signed");
    let (s, e) = w.answer(&asha, signed_answer(&print)).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(e["error"], ALREADY_ANSWERED);

    // What was kept as evidence, and what is still owed.
    let now = w.standing("contracts", &id).await;
    assert_eq!(now["signed"], false);
    assert!(now["signatories"][0]["signedAt"].is_string());
    assert!(now["signatories"][1]["signedAt"].is_null());
    let kept = w.request("asha@x.com").await.values;
    assert_eq!(kept["ip"], "203.0.113.7");
    assert_eq!(kept["userAgent"], "Browser 1");
    assert_eq!(kept["wordingHash"], print);
    assert_eq!(kept["method"], "type");

    // The last one signs: the contract is in force and everyone gets the copy.
    let ravi = w.token("ravi@x.com", "signature").await;
    let mut body = signed_answer(&print);
    body["fullName"] = json!("Ravi K");
    let (s, r) = w.answer(&ravi, body).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let contract = &w.all("contracts").await[0].values;
    assert_eq!(contract["status"], "active");
    assert_eq!(contract["signingStatus"], "signed");
    assert_eq!(contract["signatures"].as_array().unwrap().len(), 2);
    for to in ["asha@x.com", "ravi@x.com", "nisha@acme.com"] {
        assert_eq!(w.emails(to, "copy").await.len(), 1, "{to}");
    }
    let copy = w.token("asha@x.com", "copy").await;
    let (s, page) = w.h.get(&format!("/api/t/{copy}")).await;
    assert_eq!(s, StatusCode::OK, "{page}");
    assert_eq!(page["kind"], "signed-copy");
    assert!(page["page"]["paper"]["signedAt"].is_string());
    let (s, pdf) = w.download(&format!("/api/signing/{copy}/pdf"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(pdf.starts_with(b"%PDF-"));
    // A copy is to read: it signs nothing.
    let (s, e) = w.answer(&copy, signed_answer(&print)).await;
    assert_eq!((s, &e["error"]), (StatusCode::GONE, &json!(LINK_OVER)));
    let (s, _) = w.answer("nothing", signed_answer(&print)).await;
    assert_eq!(s, StatusCode::GONE);

    // Sending the copy on, and the same PDF for the team.
    let share = format!("/legal/contracts/{id}/share");
    let (s, e) = w.post(&w.nisha, &share, json!({ "to": ["x"] })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["to"], "Enter valid email addresses");
    let (_, e) = w.post(&w.nisha, &share, json!({ "to": [] })).await;
    assert_eq!(e["fields"]["to"], "Enter 1 to 10 email addresses");
    let to = json!({ "to": ["ca@x.com", "CA@x.com"], "message": "For the books" });
    let (s, r) = w.post(&w.nisha, &share, to).await;
    assert_eq!((s, &r["sent"]), (StatusCode::OK, &json!(1)));
    let sent = w.emails("ca@x.com", "copy").await;
    assert!(sent[0].1.contains("For the books"));
    assert!(
        sent[0]
            .1
            .contains("The PDF with the signatures is attached")
    );
    // What is attached is that PDF, behind the person's own link.
    let copy = w.token("ca@x.com", "copy").await;
    let notices = w.h.records.all(ORG, "notices", &Map::new()).await.unwrap();
    let file = format!("/api/signing/{copy}/pdf");
    let attached = |n: &&RecordView| {
        n.values["email"] == "ca@x.com"
            && n.values["attachments"]
                .as_str()
                .is_some_and(|a| a.ends_with(&file))
    };
    assert_eq!(notices.iter().filter(attached).count(), 1);
    let (s, pdf) = w.download(&file, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(pdf.starts_with(b"%PDF-"));
    let own = format!("/api/o/{ORG}/legal/contracts/{id}/pdf");
    let (s, _) = w.download(&own, Some(&w.nisha)).await;
    assert_eq!(s, StatusCode::OK);
    // The same paper to go on working on, as a Word file.
    let own_word = format!("/api/o/{ORG}/legal/contracts/{id}/word");
    let (s, file) = w.download(&own_word, Some(&w.nisha)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(file.starts_with(b"PK"));
    let stranger = sso("someone@else.com", false);
    for file in [&own, &own_word] {
        let (s, _) = w.download(file, Some(&stranger)).await;
        assert_ne!(s, StatusCode::OK);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn requests_are_declined_reminded_and_cancelled() {
    let w = world().await;
    let id = w.contract().await;
    let people = json!([{ "name": "Asha", "email": "asha@x.com" }, { "name": "Ravi", "email": "ravi@x.com" }]);
    w.make(&format!("contracts/{id}/ask"), json!({ "people": people }))
        .await;
    let token = w.token("asha@x.com", "signature").await;
    let (s, e) = w.answer(&token, json!({ "action": "decline" })).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["reason"], "Say why, in at most 1000 characters");
    let no = json!({ "action": "decline", "reason": "Rent is too high" });
    let (s, r) = w.answer(&token, no).await;
    assert_eq!((s, &r["status"]), (StatusCode::OK, &json!("declined")));
    let told = w.emails("nisha@acme.com", "alert").await;
    assert!(told[0].1.contains("Rent is too high"));

    // A reminder is a new link; the first one goes on working.
    let ravi = w.request("ravi@x.com").await;
    let first = w.token("ravi@x.com", "signature").await;
    let remind = format!("/legal/signature-requests/{}/remind", ravi.id);
    let (s, r) = w.post(&w.nisha, &remind, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["reminders"].as_f64(), Some(1.0));
    let second = w.token("ravi@x.com", "reminder").await;
    assert_ne!(first, second);
    for t in [&first, &second] {
        let (s, _) = w.h.get(&format!("/api/t/{t}")).await;
        assert_eq!(s, StatusCode::OK);
    }
    let asha = w.request("asha@x.com").await;
    let again = format!("/legal/signature-requests/{}/remind", asha.id);
    let (s, e) = w.post(&w.nisha, &again, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["error"], "This person has already answered");

    // Taking the one who declined off leaves the other; taking both off opens the contract again.
    for (who, status) in [(&asha, "sent-for-signature"), (&ravi, "draft")] {
        let path = format!("/legal/signature-requests/{}/cancel", who.id);
        let (s, r) = w.post(&w.nisha, &path, json!({})).await;
        assert_eq!(s, StatusCode::OK, "{r}");
        assert_eq!(r["values"]["status"], "cancelled");
        assert_eq!(w.all("contracts").await[0].values["status"], status);
        let (s, _) = w.post(&w.nisha, &path, json!({})).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    }
    let (s, _) = w.h.get(&format!("/api/t/{second}")).await;
    assert_eq!(s, StatusCode::GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn signing_is_stopped_or_completed_by_taking_people_off() {
    let w = world().await;
    let id = w.contract().await;
    let ask = format!("contracts/{id}/ask");
    let people = json!({ "people": [{ "name": "Asha", "email": "asha@x.com" }, { "name": "Ravi", "email": "ravi@x.com" }] });

    // One of two signs, then an owner stops it all: the signature is dropped and the wording opens.
    w.make(&ask, people.clone()).await;
    let print = w.standing("contracts", &id).await["fingerprint"].clone();
    let token = w.token("asha@x.com", "signature").await;
    let (s, _) = w.answer(&token, signed_answer(&print)).await;
    assert_eq!(s, StatusCode::OK);
    let stop = format!("/legal/contracts/{id}/signing/stop");
    let (s, e) = w.post(&w.nisha, &stop, json!({})).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"], MANAGERS_ONLY);
    let (s, r) = w.post(&w.owner, &stop, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["status"], "draft");
    assert!(r["values"]["signatories"].is_null());
    let path = format!("/legal/contracts/{id}");
    let (s, _) = w
        .put(&w.nisha, &path, json!({ "content": "Rent is 90" }))
        .await;
    assert_eq!(s, StatusCode::OK);

    // When the last person still owed is taken off, the signatures there complete it.
    w.make(&ask, people.clone()).await;
    let print = w.standing("contracts", &id).await["fingerprint"].clone();
    let token = w.token("asha@x.com", "signature").await;
    let (s, _) = w.answer(&token, signed_answer(&print)).await;
    assert_eq!(s, StatusCode::OK);
    let open = w.request("ravi@x.com").await;
    let path = format!("/legal/signature-requests/{}/cancel", open.id);
    let (s, _) = w.post(&w.nisha, &path, json!({})).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(w.all("contracts").await[0].values["status"], "active");
    assert_eq!(w.emails("asha@x.com", "copy").await.len(), 1);
    let (s, _) = w.post(&w.owner, &stop, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "signed by everyone");
    let (s, _) = w.post(&w.nisha, &format!("/legal/{ask}"), people).await;
    assert_eq!(s, StatusCode::CONFLICT);
    w.h.drop().await;
}

#[tokio::test]
async fn a_file_can_be_signed_and_the_team_signs_in_the_portal() {
    let w = world().await;
    let doc = w
        .make(
            "documents",
            json!({ "title": "Board resolution", "documentType": "Resolution" }),
        )
        .await;
    let id = doc["id"].as_str().unwrap();
    let me = json!({ "people": [{ "name": "Nisha Rao", "email": "nisha@acme.com" }] });
    let ask = format!("/legal/documents/{id}/ask");
    let (s, e) = w.post(&w.nisha, &ask, me.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["error"],
        "Add the wording or attach the file to sign first"
    );

    let file = files::store(
        &w.h.records.db,
        ORG,
        "nisha@acme.com",
        "resolution.pdf",
        "application/pdf",
        b"%PDF-1.4 x",
    )
    .await
    .unwrap();
    let path = format!("/legal/documents/{id}/attachment");
    let body = json!({ "attachment": { "id": file.id } });
    let (s, r) = w.put(&w.nisha, &path, body).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let (s, _) = w
        .put(&w.nisha, "/legal/policies/x/attachment", json!({}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let before = w.standing("documents", id).await["fingerprint"].clone();
    let (s, _) = w.post(&w.nisha, &ask, me).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = w.put(&w.nisha, &path, json!({ "attachment": null })).await;
    assert_eq!(
        s,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the file is what they sign"
    );

    let token = w.token("nisha@acme.com", "signature").await;
    let (_, page) = w.h.get(&format!("/api/t/{token}")).await;
    assert_eq!(page["page"]["paper"]["file"]["name"], "resolution.pdf");
    let (s, bytes) = w
        .download(&format!("/api/signing/{token}/file"), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(bytes, b"%PDF-1.4 x");

    // Signing in the portal answers the request that was emailed.
    let sig = w.signature().await;
    let sign = format!("/legal/sign/documents/{id}");
    let (s, r) = w.post(&w.nisha, &sign, sign_body(&sig)).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["signingStatus"], "signed");
    let now = w.standing("documents", id).await;
    assert_eq!(now["requests"][0]["values"]["status"], "signed");
    assert_eq!(now["fingerprint"], before);
    let own = format!("/api/o/{ORG}/legal/documents/{id}/pdf");
    let (s, pdf) = w.download(&own, Some(&w.nisha)).await;
    assert_eq!(s, StatusCode::OK);
    assert!(pdf.starts_with(b"%PDF-"));
    let (s, _) = w.get(&w.nisha, "/legal/grievances/x/pdf").await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Deleting it ends its links.
    let copy = w.token("nisha@acme.com", "copy").await;
    let path = format!("/legal/delete/documents/{id}");
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = w.h.get(&format!("/api/t/{copy}")).await;
    assert_eq!(s, StatusCode::GONE);
    w.h.drop().await;
}

#[tokio::test]
async fn people_accept_a_policy_they_were_sent() {
    let w = world().await;
    let p = w
        .make(
            "policies",
            json!({ "title": "Code of conduct", "content": "Be fair to everyone." }),
        )
        .await;
    let id = p["id"].as_str().unwrap();
    let ask = format!("/legal/policies/{id}/ask");
    let body = json!({ "people": [{ "email": "new@x.com" }], "everyone": true });
    let (s, _) = w.post(&w.nisha, &ask, body.clone()).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, e) = w.post(&w.owner, &ask, body.clone()).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        e["error"],
        "Publish the policy before asking people to accept it"
    );
    let live = json!({ "status": "published" });
    let (s, _) = w
        .put(&w.owner, &format!("/legal/policies/{id}"), live)
        .await;
    assert_eq!(s, StatusCode::OK);
    let mine = json!({ "email": "boss@acme.com", "policyIds": [id] });
    w.make("acceptances", mine).await;

    let (s, r) = w.post(&w.owner, &ask, body.clone()).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["asked"], 2);
    assert_eq!(r["skipped"], 1, "the owner accepted already");
    let (_, r) = w.post(&w.owner, &ask, body).await;
    assert_eq!((&r["asked"], &r["skipped"]), (&json!(0), &json!(3)));

    let token = w.token("new@x.com", "signature").await;
    let (_, page) = w.h.get(&format!("/api/t/{token}")).await;
    let mut yes = json!({ "action": "sign", "fingerprint": page["page"]["paper"]["fingerprint"] });
    let (_, e) = w.answer(&token, yes.clone()).await;
    assert_eq!(e["fields"]["agree"], "Tick the box to accept");
    yes["agree"] = json!(true);
    let (_, e) = w.answer(&token, yes.clone()).await;
    assert_eq!(e["fields"]["fullName"], "Type your full name");
    yes["fullName"] = json!("New Person");
    let (s, r) = w.answer(&token, yes.clone()).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let all = w.all("acceptances").await;
    let a = all
        .iter()
        .find(|a| a.values["email"] == "new@x.com")
        .unwrap();
    assert_eq!(a.values["name"], "New Person");
    assert_eq!(a.values["surface"], "website");
    assert_eq!(a.values["contentHash"], yes["fingerprint"]);
    assert_eq!(w.emails("new@x.com", "receipt").await.len(), 1);

    // A policy has no signers to stop; deleting one is for owners, and the acceptances stay.
    let stop = format!("/legal/policies/{id}/signing/stop");
    let (s, _) = w.post(&w.owner, &stop, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let path = format!("/legal/delete/policies/{id}");
    let (s, _) = w.call(&w.nisha, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = w.call(&w.owner, Method::DELETE, &path, None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(w.all("acceptances").await.len(), 2);
    let nisha = w.token("nisha@acme.com", "signature").await;
    let (s, _) = w.h.get(&format!("/api/t/{nisha}")).await;
    assert_eq!(s, StatusCode::GONE);
    let kept = "/legal/delete/acceptances/x";
    let (s, _) = w.call(&w.owner, Method::DELETE, kept, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn templates_ask_for_their_variables() {
    let w = world().await;
    let bad = json!({ "makes": "x", "content": "{{a<b}}", "category": "nope" });
    let (s, e) = w.post(&w.nisha, "/legal/templates", bad).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for key in ["title", "makes", "content", "category"] {
        assert!(e["fields"][key].is_string(), "{key} in {e}");
    }
    let t = w
        .make(
            "templates",
            json!({
                "title": "NDA", "makes": "contract", "contractType": "nda",
                "content": "<p>{{organization}} and {{Other side}}, {{today}}</p>",
            }),
        )
        .await;
    let path = format!("/legal/templates/{}", t["id"].as_str().unwrap());
    let body = json!({ "title": "NDA", "makes": "document", "content": "x" });
    let (s, e) = w.put(&w.nisha, &path, body).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["documentType"], "Document type is required");

    let start = format!("{path}/use");
    let (s, e) = w.post(&w.nisha, &start, json!({})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["values.Other side"], "Fill in Other side");
    let body = json!({ "values": { "Other side": "Ravi & Co", "organization": "Fake" }, "counterparty": "Ravi & Co" });
    let (s, r) = w.post(&w.nisha, &start, body).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    assert_eq!(r["makes"], "contract");
    let made = &r["record"]["values"];
    let words = made["content"].as_str().unwrap();
    assert!(words.starts_with("<p>Acme and Ravi &amp; Co, "), "{words}");
    assert_eq!(made["title"], "NDA");
    assert_eq!(made["type"], "nda");
    assert_eq!(made["ownerEmail"], "nisha@acme.com");
    let used = &w.all("templates").await[0].values["used"];
    assert_eq!(used.as_f64(), Some(1.0));

    // The same template as a document.
    let body = json!({ "title": "NDA", "makes": "document", "documentType": "Letter", "content": "Dear {{Name}}" });
    let (s, t) = w.put(&w.nisha, &path, body).await;
    assert_eq!(s, StatusCode::OK, "{t}");
    let body = json!({ "title": "For Ravi", "values": { "name": "Ravi" } });
    let (_, r) = w.post(&w.nisha, &start, body).await;
    assert_eq!(r["record"]["values"]["content"], "Dear Ravi");
    assert_eq!(r["record"]["values"]["title"], "For Ravi");
    let (s, _) = w
        .post(&w.nisha, "/legal/templates/none/use", json!({}))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    w.h.drop().await;
}

#[tokio::test]
async fn requests_to_legal_are_answered_by_email() {
    let w = world().await;
    let set = json!({ "settings": { "alertEmails": ["team@acme.com"] } });
    let (s, _) = w.put(&w.owner, "/legal/settings", set).await;
    assert_eq!(s, StatusCode::OK);
    let bad = json!({ "kind": "nope", "priority": "max", "neededBy": "soon" });
    let (s, e) = w.post(&w.nisha, "/legal/requests", bad).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for key in ["subject", "description", "kind", "priority", "neededBy"] {
        assert!(e["fields"][key].is_string(), "{key} in {e}");
    }
    let r = w
        .make(
            "requests",
            json!({ "subject": "Check this NDA", "kind": "review", "description": "Two pages", "neededBy": "2026-12-31" }),
        )
        .await;
    assert_eq!(r["values"]["requestNo"], "REQ-000001");
    assert_eq!(r["values"]["email"], "nisha@acme.com");
    assert_eq!(r["values"]["raisedVia"], "portal");
    assert_eq!(w.emails("team@acme.com", "alert").await.len(), 1);

    let path = format!("/legal/requests/{}", r["id"].as_str().unwrap());
    let (s, e) = w
        .put(&w.nisha, &path, json!({ "status": "declined" }))
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["answer"], "Say why the request is declined");
    let (_, e) = w
        .put(&w.nisha, &path, json!({ "assignee": "who@else.com" }))
        .await;
    assert_eq!(
        e["fields"]["assignee"],
        "Choose someone of your organization"
    );
    let body = json!({ "status": "in-progress", "assignee": "boss@acme.com" });
    let (s, r) = w.put(&w.nisha, &path, body).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(w.emails("boss@acme.com", "alert").await.len(), 1);
    let body = json!({ "status": "done", "answer": "Fine to sign", "version": r["version"] });
    let (_, r) = w.put(&w.owner, &path, body).await;
    assert!(r["values"]["closedAt"].is_string(), "{r}");
    let told = w.emails("nisha@acme.com", "request").await;
    let last = told.last().unwrap();
    assert_eq!(last.0, "Your request REQ-000001 is done");
    assert!(last.1.contains("Fine to sign"));
    let body = json!({ "status": "waiting", "assignee": "" });
    let (_, r) = w.put(&w.owner, &path, body).await;
    assert!(r["values"]["closedAt"].is_null(), "{r}");
    assert!(r["values"]["assignee"].is_null());
    let after = w.emails("nisha@acme.com", "request").await;
    assert_eq!(after.len(), told.len() + 1);
    w.h.drop().await;
}

#[tokio::test]
async fn settings_are_checked_and_decide_how_people_sign() {
    let w = world().await;
    let path = "/legal/settings";
    let (s, now) = w.get(&w.nisha, path).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(now["settings"]["expiryDays"], 30);
    assert!(now["version"].is_null());
    let url = now["publicUrl"].as_str().unwrap();
    assert!(url.ends_with("/p/acme"), "{url}");
    let body = |s: Value| json!({ "settings": s });
    let (s, _) = w.put(&w.nisha, path, body(json!({}))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let bad = json!({
        "allowDraw": false, "allowType": false, "allowUpload": false,
        "expiryDays": 0, "reminderDays": 400, "alertEmails": ["nobody"],
    });
    let (s, e) = w.put(&w.owner, path, body(bad)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    for key in ["allowDraw", "expiryDays", "reminderDays", "alertEmails"] {
        assert!(e["fields"][key].is_string(), "{key} in {e}");
    }
    let chosen =
        json!({ "allowDraw": false, "expiryDays": 5, "alertEmails": [" A@x.com", "a@x.com", ""] });
    let (s, saved) = w.put(&w.owner, path, body(chosen)).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["settings"]["alertEmails"], json!(["a@x.com"]));
    let stale = json!({ "settings": {}, "version": 99 });
    let (s, _) = w.put(&w.owner, path, stale).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let id = w.contract().await;
    let sig = w.signature().await;
    let sign = format!("/legal/sign/contracts/{id}");
    let (s, e) = w.post(&w.nisha, &sign, sign_body(&sig)).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e["fields"]["method"], "This way of signing is switched off");
    assert_eq!(w.standing("contracts", &id).await["expiryDays"], 5);
    w.h.drop().await;
}

/// Runs the hourly reminders as the server does.
async fn tick(w: &World) {
    schedule::due_now(&w.h.records, "legal-reminders")
        .await
        .unwrap();
    w.h.run_schedules().await;
}

#[tokio::test]
async fn the_clock_says_everything_due_once() {
    let w = world().await;
    let now = crate::rules::now_rfc3339();
    let day = |n: i64| add_days(&now[..10], n);
    let ops = "ops@x.com";
    for (module, values) in [
        (
            "obligations",
            json!({ "title": "Pay rent", "dueDate": day(3), "status": "pending", "ownerEmail": ops }),
        ),
        (
            "obligations",
            json!({ "title": "Far away", "dueDate": day(60), "status": "pending", "ownerEmail": ops }),
        ),
        (
            "obligations",
            json!({ "title": "Nobody to tell", "dueDate": day(0), "status": "pending" }),
        ),
        (
            "obligations",
            json!({ "title": "Insurance", "dueDate": "2026-01-31", "status": "done", "frequency": "monthly" }),
        ),
        (
            "compliance",
            json!({ "task": "File GST", "regulation": "gst", "dueDate": day(-2), "status": "in-progress", "ownerEmail": ops }),
        ),
    ] {
        let path = format!("/m/{module}");
        let (s, r) = w.post(&w.nisha, &path, json!({ "values": values })).await;
        assert_eq!(s, StatusCode::CREATED, "{r}");
    }
    for (title, end, renews) in [
        ("Ends soon", day(10), false),
        ("Over", day(-1), false),
        ("Renewed", day(-1), true),
    ] {
        let body = json!({ "title": title, "status": "active", "endDate": end, "autoRenews": renews, "ownerEmail": ops });
        w.make("contracts", body).await;
    }
    tick(&w).await;
    tick(&w).await;

    let mut subjects: Vec<String> = w
        .emails(ops, "reminder")
        .await
        .into_iter()
        .map(|m| m.0)
        .collect();
    subjects.sort();
    let mut wanted = vec![
        format!("Ends soon ends on {}", day(10)),
        format!("File GST was due on {}", day(-2)),
        format!("Over ended on {}", day(-1)),
        format!("Pay rent is due on {}", day(3)),
        format!(
            "Renewed reached its end date {} and renewed by itself",
            day(-1)
        ),
    ];
    wanted.sort();
    assert_eq!(subjects, wanted);
    let contracts = w.all("contracts").await;
    let status = |title: &str| {
        let c = contracts.iter().find(|c| c.values["title"] == title);
        c.unwrap().values["status"].clone()
    };
    assert_eq!(status("Over"), "expired");
    assert_eq!(status("Renewed"), "active");
    let mut insurance = w.all("obligations").await;
    insurance.retain(|o| o.values["title"] == "Insurance");
    assert_eq!(insurance.len(), 2, "the next one is made once");
    assert!(
        insurance
            .iter()
            .any(|o| o.values["dueDate"] == "2026-02-28" && o.values["status"] == "pending")
    );
    w.h.drop().await;
}

#[tokio::test]
async fn signers_are_reminded_until_their_time_is_up() {
    let w = world().await;
    let today = crate::rules::now_rfc3339();
    let at = |days: i64| format!("{}T10:00:00Z", add_days(&today[..10], days));
    let id = w.contract().await;
    let people = json!({ "people": [{ "name": "Asha", "email": "asha@x.com" }] });
    w.make(&format!("contracts/{id}/ask"), people).await;
    tick(&w).await;
    assert!(w.emails("asha@x.com", "reminder").await.is_empty());
    work::sweep(&w.h.records, ORG, &at(4)).await.unwrap();
    assert_eq!(w.emails("asha@x.com", "reminder").await.len(), 1);
    work::sweep(&w.h.records, ORG, &at(40)).await.unwrap();
    let request = w.request("asha@x.com").await;
    assert_eq!(request.values["status"], "expired");
    // A reminder by hand opens it again.
    let path = format!("/legal/signature-requests/{}/remind", request.id);
    let (s, r) = w.post(&w.nisha, &path, json!({})).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    assert_eq!(r["values"]["status"], "sent");
    w.h.drop().await;
}

#[tokio::test]
async fn a_sent_email_keeps_no_link() {
    let w = world().await;
    let mut kept = Vec::new();
    for (to, status) in [("a@acme.com", "sent"), ("b@acme.com", "failed")] {
        let doc = w
            .make(
                "documents",
                json!({ "title": "NDA", "documentType": "nda", "content": "Keep it secret" }),
            )
            .await;
        let id = doc["id"].as_str().unwrap();
        w.make(
            &format!("documents/{id}/ask"),
            json!({ "people": [{ "name": "Asha", "email": to }] }),
        )
        .await;
        let notice = w
            .all("notices")
            .await
            .into_iter()
            .find(|n| n.values["email"] == to)
            .unwrap();
        assert!(notice.values["summary"].as_str().unwrap().contains("/s/"));
        w.h.send(Envelope::new(
            "communications.messages.updated",
            "communications",
            ORG,
            "integrations@events",
            0,
            json!({ "id": "m1", "title": "x", "values": { "status": status }, "changed": ["status"],
                    "source": format!("legal.notices:{}", notice.id) }),
        ))
        .await;
        let now = w.all("notices").await;
        let now = now.iter().find(|n| n.id == notice.id).unwrap();
        assert_eq!(now.values["status"], status);
        kept.push(now.values["summary"].as_str().unwrap().contains("/s/"));
    }
    // One that failed can still be sent again.
    assert_eq!(kept, [false, true]);
    w.h.drop().await;
}
