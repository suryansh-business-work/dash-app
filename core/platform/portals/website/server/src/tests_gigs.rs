//! Gigs end to end against MongoDB: the team's pages, the public board, freelancers with their private link, contacts
//! with their log, partners through the Client portal's events, and the MCP tools.

use crate::tests::{ADMIN, MEMBER, ORG, World, world_with};
use crate::tests_sites::{call, tool as tool_at_once};
use axum::http::{Method, StatusCode};
use mongodb::bson::{Document, doc};
use portal_engine::events::Envelope;
use portal_engine::testing::{McpClient, member_event, org_event, said, sso};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;
const CREATED: StatusCode = StatusCode::CREATED;
const REFUSED: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;
const MISSING: StatusCode = StatusCode::NOT_FOUND;
const FORBIDDEN: StatusCode = StatusCode::FORBIDDEN;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
const PHONE: &str = "+91 98765 43210";
const PARTNER: &str = "kiran@partner.in";
const PARTNER_PHONE: &str = "+91 91234 56789";
const ASKED: &str = "client.gig-requests.created";
const STATE: &str = "website.gig-posts.snapshot";

/// No phone number and no address of these people in an answer.
fn no_contact(v: &Value, email: &str) {
    let text = said(v);
    for secret in ["98765", "91234", email, PARTNER] {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

impl World {
    /// The settings of an organization that takes gigs, with "Photo" and "Food" as kinds of work.
    async fn gig_setup(&self, extra: Value) -> Value {
        let mut values = json!({
            "open": true, "intro": "Work at our fairs", "alertEmail": "team@acme.com",
            "categories": [
                { "name": "Photo", "roles": ["Photographer", "Editor"] },
                { "name": "Food", "roles": ["Cook"] },
            ],
        });
        let extra = extra.as_object().unwrap().clone();
        values.as_object_mut().unwrap().extend(extra);
        let body = Some(json!({ "values": values }));
        let (s, b) = self
            .call(&self.admin, Method::PUT, "/gig-setup", body)
            .await;
        assert_eq!(s, OK, "{b}");
        b["setup"].clone()
    }

    async fn gig(&self, extra: Value) -> String {
        let mut values = json!({ "title": "Shoot our fair", "category": "photo", "roles": ["Photographer"], "city": "Pune" });
        let extra = extra.as_object().unwrap().clone();
        values.as_object_mut().unwrap().extend(extra);
        let (s, b) = self.post("/gigs", json!({ "values": values })).await;
        assert_eq!(s, CREATED, "{b}");
        b["id"].as_str().unwrap().to_owned()
    }

    async fn out(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let path = format!("/api/public/o/{ORG}{path}");
        // Every call from its own address: the limits have their own test.
        let ip = format!("10.0.{}.{}", rand_byte(), rand_byte());
        let from = [("x-real-ip", ip.as_str())];
        self.h
            .call_with(Method::POST, &path, Some(body), None, &from)
            .await
    }

    async fn board(&self, query: &str) -> Value {
        let path = format!("/gigs{query}");
        let (s, b) = self.public(Method::GET, &path, None).await;
        assert_eq!(s, OK, "{b}");
        b
    }

    /// The token of the last private link this address got by email.
    async fn link_of(&self, email: &str) -> String {
        let told = self.h.told("website.notices.created").await;
        let letter = told
            .iter()
            .rfind(|n| n["email"] == email && n["secret"] == true)
            .unwrap_or_else(|| panic!("no letter for {email}"));
        let body = letter["message"].as_str().unwrap();
        let from = body.find("#me=").expect("a link") + 4;
        body[from..].split('"').next().unwrap().to_owned()
    }

    /// A confirmed freelancer: the id and the private token.
    async fn freelancer(&self, name: &str, email: &str, extra: Value) -> (String, String) {
        let mut values = person(name, email);
        let extra = extra.as_object().unwrap().clone();
        values.as_object_mut().unwrap().extend(extra);
        let (s, b) = self.out("/freelancers", values.clone()).await;
        assert_eq!(s, CREATED, "{b}");
        let token = self.link_of(email).await;
        let body = json!({ "token": token, "profile": values });
        let (s, b) = self.out("/freelancers/me/save", body).await;
        assert_eq!(s, OK, "{b}");
        let found = self.get("/freelancers").await.1;
        let rows = found["items"].as_array().unwrap();
        let row = rows.iter().find(|r| r["name"] == name).expect("listed");
        (row["freelancer"].as_str().unwrap().to_owned(), token)
    }

    /// A partner asks through the Client portal; the answer it gets.
    async fn partner(&self, email: &str, values: Value) -> Value {
        let mut asked =
            json!({ "request": "r1", "email": email, "name": "Kiran", "phone": PARTNER_PHONE });
        let values = values.as_object().unwrap().clone();
        asked.as_object_mut().unwrap().extend(values);
        let data = json!({ "values": asked });
        self.h
            .send(Envelope::new(ASKED, "client", ORG, email, 0, data))
            .await;
        self.h.told(STATE).await.pop().unwrap_or_default()
    }

    async fn left(&self, table: &str) -> u64 {
        let rows = self.h.records.db.collection::<Document>(table);
        rows.count_documents(doc! {}).await.unwrap()
    }
}

/// A tool call the person said yes to.
async fn tool(c: &mut McpClient, name: &str, args: Value) -> Value {
    tool_at_once(c, name, agreed(name, args)).await
}

fn agreed(name: &str, mut args: Value) -> Value {
    if !["list", "get", "find"].contains(&name.split('_').next().unwrap()) {
        args["confirm"] = json!(true);
        if args["reason"].is_null() {
            args["reason"] = json!("They asked for it");
        }
    }
    args
}

fn rand_byte() -> u8 {
    portal_engine::seal::token(4).as_bytes()[0]
}

fn person(name: &str, email: &str) -> Value {
    json!({
        "name": name, "email": email, "phone": PHONE, "categories": ["photo"], "skills": ["Photographer", "Drone"], "city": "Pune",
        "consent": true,
    })
}

fn rows(v: &Value) -> Vec<&str> {
    let items = v["items"].as_array().unwrap().iter();
    items
        .filter_map(|r| r["title"].as_str().or(r["name"].as_str()))
        .collect()
}

#[tokio::test]
async fn the_settings_hold_the_kinds_of_work() {
    let w = world_with(true).await;
    let (s, b) = w.get("/gig-setup").await;
    assert_eq!((s, &b["canEdit"]), (OK, &json!(false)));
    assert_eq!(b["setup"]["open"], false);
    assert_eq!(b["setup"]["partnerPosts"], "review");
    let body = json!({ "values": { "open": true } });
    let put = |who: &str, body: Value| {
        let who = who.to_owned();
        let w = &w;
        async move { w.call(&who, Method::PUT, "/gig-setup", Some(body)).await }
    };
    assert_eq!(put(&w.member, body).await.0, FORBIDDEN);

    let saved = w.gig_setup(json!({})).await;
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["categories"][0]["id"], "photo");
    let told = w.h.told("website.gig-setup.snapshot").await;
    assert_eq!(told[0]["categories"][1]["name"], "Food");
    assert!(told[0].get("alertEmail").is_none());

    // An older page does not write over a newer save, and a wrong list says where.
    let old = json!({ "values": { "open": false }, "version": 0 });
    assert_eq!(put(&w.admin, old).await.0, CONFLICT);
    let wrong = json!({ "values": { "categories": [{ "name": "" }] } });
    let (s, b) = put(&w.admin, wrong).await;
    assert_eq!(s, REFUSED);
    assert!(b["fields"]["categories.0.name"].is_string(), "{b}");

    // What a gig uses is switched off, not deleted.
    w.gig(json!({})).await;
    let mut kinds = saved["categories"].clone();
    let photo = kinds.as_array_mut().unwrap().remove(0);
    let (s, b) = put(&w.admin, json!({ "values": { "categories": kinds } })).await;
    assert_eq!(s, REFUSED);
    assert!(b["error"].as_str().unwrap().contains("Photo"), "{b}");
    let mut off = photo;
    off["active"] = json!(false);
    let (s, _) = put(&w.admin, json!({ "values": { "categories": [off] } })).await;
    assert_eq!(s, OK);

    // A Client portal that starts hears it again; another one does not ask here.
    let before = w.h.told("website.gig-setup.snapshot").await.len();
    let started = |from| Envelope::new("platform.snapshot.requested", from, "", "", 0, json!({}));
    w.h.send(started("hr")).await;
    w.h.send(started("client")).await;
    let told = w.h.told("website.gig-setup.snapshot").await;
    assert_eq!(told.len(), before + 1);
    w.h.drop().await;
}

#[tokio::test]
async fn the_team_runs_its_gigs() {
    let w = world_with(true).await;
    w.gig_setup(json!({})).await;
    let (s, b) = w.post("/gigs", json!({ "values": {} })).await;
    assert_eq!(s, REFUSED);
    assert_eq!(b["fields"]["city"], "City is required");
    assert_eq!(b["fields"]["category"], "Choose a category");

    let id = w
        .gig(json!({ "workStart": "2100-01-01", "budget": 5000, "budgetPer": "day", "area": "Baner" }))
        .await;
    let (_, list) = w.get("/gigs").await;
    let row = &list["rows"][0];
    assert_eq!(row["gig"]["values"]["budget"], 5000.0);
    assert_eq!(row["gig"]["values"]["postedBy"], "team");
    assert_eq!(list["numbers"]["open"], 1);
    assert_eq!(list["numbers"]["categories"], 2);
    assert_eq!(list["canReveal"], false);
    let board = list["boardUrl"].as_str().unwrap();
    assert!(board.ends_with("/gigs/acme"), "{board}");

    // A form cannot set what is not on it.
    let path = format!("/gigs/{id}");
    let version = row["gig"]["version"].clone();
    let change = json!({ "values": { "title": "Shoot our big fair", "status": "closed", "poster": "x" }, "version": version });
    let (s, b) = w
        .call(&w.member, Method::PUT, &path, Some(change.clone()))
        .await;
    assert_eq!(s, OK, "{b}");
    assert_eq!(b["values"]["title"], "Shoot our big fair");
    assert_eq!(b["values"]["status"], "open");
    assert_eq!(b["values"]["area"], "Baner");
    let (s, _) = w.call(&w.member, Method::PUT, &path, Some(change)).await;
    assert_eq!(s, CONFLICT);

    let status = format!("{path}/status");
    for (to, expect) in [
        ("rejected", REFUSED),
        ("gone", REFUSED),
        ("closed", OK),
        ("closed", REFUSED),
        ("open", OK),
    ] {
        let (s, b) = w.post(&status, json!({ "status": to })).await;
        assert_eq!(s, expect, "{to}: {b}");
    }
    let (s, _) = w.call(&w.member, Method::DELETE, &path, None).await;
    assert_eq!(s, OK);
    assert_eq!(w.get(&format!("{path}/interests")).await.0, MISSING);
    assert_eq!(w.get("/gigs").await.1["numbers"]["total"], 0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_board_is_public_only_when_it_is_open() {
    let w = world_with(true).await;
    let (s, _) = w.public(Method::GET, "/gigs", None).await;
    assert_eq!(s, MISSING);
    w.gig_setup(json!({})).await;
    let first = w
        .gig(json!({ "description": "Bring a drone", "budget": 9000 }))
        .await;
    let cook =
        json!({ "title": "Cook for us", "category": "food", "roles": ["Cook"], "city": "Goa" });
    w.gig(cook).await;
    let over = json!({ "title": "Last year", "workStart": "2020-01-01" });
    let over = w.gig(over).await;
    let closed = w.gig(json!({ "title": "Closed one" })).await;
    w.post(
        &format!("/gigs/{closed}/status"),
        json!({ "status": "closed" }),
    )
    .await;

    let all = w.board("").await;
    assert_eq!(rows(&all), ["Cook for us", "Shoot our fair"]);
    assert_eq!(all["cities"], json!(["Goa", "Pune"]));
    assert_eq!(all["org"], "Acme");
    assert_eq!(all["categories"][0]["roles"][0], "Photographer");
    assert!(all["consent"].as_str().unwrap().contains("take my profile"));
    for (query, expect) in [
        ("?category=food", vec!["Cook for us"]),
        ("?city=pune", vec!["Shoot our fair"]),
        ("?role=cook", vec!["Cook for us"]),
        ("?q=drone%20fair", vec!["Shoot our fair"]),
        ("?q=nothing", vec![]),
        ("?page=2", vec![]),
    ] {
        assert_eq!(rows(&w.board(query).await), expect, "{query}");
    }
    let one = |id: &str| format!("/gigs/{id}");
    let (s, b) = w.public(Method::GET, &one(&first), None).await;
    assert_eq!((s, &b["budget"]), (OK, &json!(9000.0)));
    assert_eq!(b["categoryName"], "Photo");
    for hidden in ["status", "poster", "postedBy", "createdBy"] {
        assert!(b.get(hidden).is_none(), "{hidden}");
    }
    for gone in [&closed, &over] {
        let (s, _) = w.public(Method::GET, &one(gone), None).await;
        assert_eq!(s, MISSING);
    }
    w.h.drop().await;
}

#[tokio::test]
async fn a_freelancer_joins_by_email_and_leaves_again() {
    let w = world_with(true).await;
    w.gig_setup(json!({})).await;
    let mail = "asha@mail.in";
    let mut wrong = person("A", "nope");
    wrong["consent"] = json!(false);
    let (s, b) = w.out("/freelancers", wrong).await;
    assert_eq!(s, REFUSED);
    for key in ["name", "email", "consent"] {
        assert!(b["fields"][key].is_string(), "{key}: {b}");
    }
    // A robot hears the same words and nothing is kept.
    let mut robot = person("Robot", "robot@mail.in");
    robot["website"] = json!("x");
    let (_, thanks) = w.out("/freelancers", robot).await;
    assert_eq!(w.left("_freelancers").await, 0);

    let (s, b) = w.out("/freelancers", person("Asha Rao", mail)).await;
    assert_eq!((s, &b["message"]), (CREATED, &thanks["message"]));
    assert_eq!(rows(&w.get("/freelancers").await.1).len(), 0);
    // Its first words may be mended until the owner confirmed them.
    w.out("/freelancers", person("Asha R", mail)).await;
    let token = w.link_of(mail).await;
    let me = json!({ "token": token });
    let (_, mine) = w.out("/freelancers/me", me.clone()).await;
    assert_eq!(mine["profile"]["name"], "Asha R");
    assert_eq!(mine["confirmed"], false);
    // Looking is not confirming.
    assert_eq!(w.get("/freelancers").await.1["total"], 0);
    let save = |name: &str| json!({ "token": token, "profile": person(name, "other@mail.in") });
    let (s, b) = w.out("/freelancers/me/save", save("Asha Rao")).await;
    assert_eq!((s, &b["confirmed"]), (OK, &json!(true)));
    assert_eq!(b["email"], mail);
    let (s, _) = w.out("/freelancers/me/save", save("A")).await;
    assert_eq!(s, REFUSED);

    // Someone else who types this address changes nothing and cannot tell that she is here.
    let (s, b) = w.out("/freelancers", person("Not Asha", mail)).await;
    assert_eq!((s, &b["message"]), (CREATED, &thanks["message"]));
    assert_eq!(
        rows(&w.get("/freelancers").await.1),
        ["Asha Rao"],
        "unchanged"
    );
    let (_, known) = w
        .out("/freelancers/link", json!({ "email": " Asha@mail.in" }))
        .await;
    let (_, unknown) = w
        .out("/freelancers/link", json!({ "email": "who@mail.in" }))
        .await;
    assert_eq!(known, unknown);
    // Three links a day, however often someone asks; none of them is a record the team reads.
    let letters = w.h.told("website.notices.created").await;
    assert_eq!(letters.iter().filter(|n| n["email"] == mail).count(), 3);
    assert_eq!(w.left("notices").await, 0);

    // Leaving works with the board closed too, and takes everything along.
    w.gig_setup(
        json!({ "open": false, "categories": w.get("/gig-setup").await.1["setup"]["categories"] }),
    )
    .await;
    assert_eq!(w.out("/freelancers/me", me.clone()).await.0, OK);
    assert_eq!(
        w.out("/freelancers", person("B C", "b@mail.in")).await.0,
        MISSING
    );
    assert_eq!(
        w.out("/freelancers/link", json!({ "email": mail })).await.0,
        MISSING
    );
    let (s, _) = w.out("/freelancers/me/withdraw", me.clone()).await;
    assert_eq!(s, OK);
    assert_eq!(w.out("/freelancers/me", me).await.0, MISSING);
    assert_eq!(w.left("_freelancers").await, 0);
    assert_eq!(w.left("_freelancer_links").await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn one_tap_says_i_am_interested() {
    let w = world_with(true).await;
    w.gig_setup(json!({})).await;
    let gig = w.gig(json!({})).await;
    let tap = format!("/gigs/{gig}/interest");
    w.out("/freelancers", person("New Person", "new@mail.in"))
        .await;
    let new = w.link_of("new@mail.in").await;
    let (s, b) = w.out(&tap, json!({ "token": new })).await;
    assert_eq!(
        (s, &b["error"]),
        (REFUSED, &json!("Save your profile first."))
    );

    let (id, token) = w.freelancer("Asha Rao", "asha@mail.in", json!({})).await;
    let yes = json!({ "token": token, "message": "I have a drone" });
    let call_me = json!({ "token": token, "message": "Call 98765 43210" });
    assert_eq!(w.out(&tap, call_me).await.0, REFUSED);
    for _ in 0..2 {
        let (s, b) = w.out(&tap, yes.clone()).await;
        assert_eq!((s, &b["interested"]), (OK, &json!([gig])), "{b}");
    }
    let (_, who) = w.get(&format!("/gigs/{gig}/interests")).await;
    assert_eq!(rows(&who), ["Asha Rao"]);
    assert_eq!(who["items"][0]["message"], "I have a drone");
    assert_eq!(who["items"][0]["categories"], json!(["Photo"]));
    no_contact(&who, "asha@mail.in");
    let (_, list) = w.get("/gigs").await;
    assert_eq!(list["rows"][0]["interests"], 1);
    assert_eq!(list["numbers"]["interests"], 1);
    assert_eq!(list["numbers"]["freelancers"], 1);
    // The team hears of it once, without the contact.
    let letters = w.h.told("website.notices.created").await;
    let alerts: Vec<&Value> = letters
        .iter()
        .filter(|n| n["email"] == "team@acme.com")
        .collect();
    assert_eq!(alerts.len(), 1);
    no_contact(alerts[0], "asha@mail.in");

    // Blocked: out of the list, and the link stops.
    let block = |blocked: bool| {
        let path = format!("/freelancers/{id}/block");
        let w = &w;
        async move {
            let body = Some(json!({ "blocked": blocked }));
            w.call(&w.admin, Method::POST, &path, body).await.0
        }
    };
    assert_eq!(block(true).await, OK);
    assert!(rows(&w.get(&format!("/gigs/{gig}/interests")).await.1).is_empty());
    assert_eq!(w.out(&tap, yes.clone()).await.0, MISSING);
    assert_eq!(block(false).await, OK);

    let back = json!({ "token": token, "interested": false });
    assert_eq!(w.out(&tap, back).await.1["interested"], json!([]));
    w.out(&tap, yes.clone()).await;
    let status = format!("/gigs/{gig}/status");
    w.post(&status, json!({ "status": "closed" })).await;
    let (s, b) = w.out(&tap, yes).await;
    assert_eq!((s, &b["error"]), (REFUSED, &json!("This gig is closed.")));
    w.out("/freelancers/me/withdraw", json!({ "token": token }))
        .await;
    assert_eq!(w.left("_gig_interests").await, 0);
    w.h.drop().await;
}

#[tokio::test]
async fn the_directory_hides_contacts_and_a_look_is_written_down() {
    let w = world_with(true).await;
    w.gig_setup(json!({})).await;
    let gig = w.gig(json!({})).await;
    let mail = "asha@mail.in";
    let (id, _) = w.freelancer("Asha Rao", mail, json!({})).await;
    let cook =
        json!({ "city": "Goa", "categories": ["food"], "skills": ["Cook"], "available": false });
    let (cook, _) = w.freelancer("Om Das", "om@mail.in", cook).await;
    for (query, expect) in [
        ("", vec!["Om Das", "Asha Rao"]),
        ("?q=drone", vec!["Asha Rao"]),
        ("?category=food", vec!["Om Das"]),
        ("?city=pune", vec!["Asha Rao"]),
        ("?available=true", vec!["Asha Rao"]),
        ("?page=2", vec![]),
        // Guessing a contact by searching for it finds nobody.
        ("?q=98765", vec![]),
        ("?q=asha%40mail.in", vec![]),
    ] {
        let (s, b) = w.get(&format!("/freelancers{query}")).await;
        assert_eq!(s, OK, "{b}");
        assert_eq!(rows(&b), expect, "{query}");
        no_contact(&b, mail);
    }

    let ask = |who: &str, body: Value| {
        let who = who.to_owned();
        let w = &w;
        async move {
            w.call(&who, Method::POST, "/gig-contacts", Some(body))
                .await
        }
    };
    let why = json!({ "freelancer": id, "gig": gig, "reason": "To call her about the fair" });
    assert_eq!(ask(&w.member, why.clone()).await.0, FORBIDDEN);
    let (s, b) = ask(&w.admin, json!({ "freelancer": id, "reason": " " })).await;
    assert_eq!(s, REFUSED);
    assert!(b["fields"]["reason"].is_string());
    assert_eq!(w.left("_gig_contact_log").await, 0);
    let (s, b) = ask(&w.admin, why.clone()).await;
    assert_eq!(
        (s, &b["phone"], &b["email"]),
        (OK, &json!(PHONE), &json!(mail))
    );
    for (body, expect) in [
        (
            json!({ "freelancer": "nobody", "reason": "why not" }),
            MISSING,
        ),
        (json!({ "reason": "why not" }), MISSING),
        (json!({ "gig": gig, "reason": "why not" }), MISSING),
    ] {
        assert_eq!(ask(&w.admin, body).await.0, expect);
    }
    assert_eq!(w.get("/gig-contacts").await.0, FORBIDDEN);
    let log = || async { w.call(&w.admin, Method::GET, "/gig-contacts", None).await.1 };
    let rows_now = log().await;
    let row = &rows_now["items"][0];
    assert_eq!(rows_now["items"].as_array().unwrap().len(), 1);
    assert_eq!(row["by"], ADMIN);
    assert_eq!(row["name"], "Asha Rao");
    assert_eq!(row["reason"], "To call her about the fair");
    assert_eq!(row["gigTitle"], "Shoot our fair");
    assert!(row["at"].is_string());
    no_contact(&rows_now, mail);

    // Members may look when the settings say so.
    let kinds = w.get("/gig-setup").await.1["setup"]["categories"].clone();
    w.gig_setup(json!({ "revealBy": "members", "categories": kinds }))
        .await;
    assert_eq!(ask(&w.member, why).await.0, OK);

    // Enough for a day is enough.
    let table = w.h.records.db.collection::<Document>("_gig_contact_log");
    let now = mongodb::bson::DateTime::now();
    let many = (0..50).map(|_| doc! { "org": ORG, "by": ADMIN, "at": now });
    table.insert_many(many).await.unwrap();
    let body = json!({ "freelancer": cook, "reason": "One more" });
    assert_eq!(ask(&w.admin, body).await.0, StatusCode::TOO_MANY_REQUESTS);

    // Only a manager takes someone out; the log keeps the look, not the name.
    let path = format!("/freelancers/{id}");
    let drop = |who: String| {
        let (w, path) = (&w, &path);
        async move { w.call(&who, Method::DELETE, path, None).await.0 }
    };
    assert_eq!(drop(w.member.clone()).await, FORBIDDEN);
    assert_eq!(drop(w.admin.clone()).await, OK);
    assert_eq!(drop(w.admin.clone()).await, MISSING);
    let after = log().await;
    assert!(said(&after).contains("Someone who left"));
    assert!(!said(&after).contains("Asha"));
    w.h.drop().await;
}

#[tokio::test]
async fn a_partner_posts_through_the_client_portal() {
    let w = world_with(true).await;
    w.gig_setup(json!({ "partnerPosts": "off" })).await;
    let values = json!({ "title": "Serve at our stall", "category": "food", "roles": ["Cook"], "city": "Goa" });
    let save = json!({ "action": "save", "post": "p1", "gig": values });
    let no = w.partner(PARTNER, save.clone()).await;
    assert_eq!(no["ok"], false);
    assert_eq!(no["problem"], "Partners cannot post gigs here.");

    let kinds = w.get("/gig-setup").await.1["setup"]["categories"].clone();
    w.gig_setup(json!({ "partnerPosts": "review", "categories": kinds }))
        .await;
    let wrong = json!({ "action": "save", "post": "p1", "gig": { "title": "x" } });
    let no = w.partner(PARTNER, wrong).await;
    assert_eq!(no["fields"]["city"], "City is required");

    let yes = w.partner(PARTNER, save.clone()).await;
    assert_eq!((&yes["ok"], &yes["request"]), (&json!(true), &json!("r1")));
    let state = || async {
        let mut told = w.h.told(STATE).await;
        told.retain(|t| t["status"].is_string());
        told.pop().unwrap()
    };
    assert_eq!(state().await["status"], "review");
    let (_, list) = w.get("/gigs").await;
    let row = &list["rows"][0];
    let gig = row["gig"]["id"].as_str().unwrap().to_owned();
    assert_eq!(row["gig"]["values"]["poster"], "Kiran");
    assert_eq!(list["numbers"]["review"], 1);
    no_contact(&list, PARTNER);
    assert!(w.board("").await["items"].as_array().unwrap().is_empty());
    let letters = w.h.told("website.notices.created").await;
    assert!(
        letters[0]["subject"]
            .as_str()
            .unwrap()
            .contains("to review")
    );
    // The record's own history and events do not name the address either.
    let (_, kept) = w
        .call(&w.admin, Method::GET, &format!("/m/gigs/{gig}"), None)
        .await;
    no_contact(&kept, PARTNER);
    for ev in w.h.told("website.gigs.created").await {
        no_contact(&ev, PARTNER);
    }

    // Not accepted needs a reason, which the partner reads; new words go to review again.
    let status = format!("/gigs/{gig}/status");
    assert_eq!(
        w.post(&status, json!({ "status": "rejected" })).await.0,
        REFUSED
    );
    let note = json!({ "status": "rejected", "note": "Say what you pay" });
    assert_eq!(w.post(&status, note).await.0, OK);
    assert_eq!(state().await["note"], "Say what you pay");
    let reopen = json!({ "action": "reopen", "post": "p1" });
    assert_eq!(w.partner(PARTNER, reopen.clone()).await["ok"], false);
    w.partner(PARTNER, save.clone()).await;
    assert_eq!(state().await["status"], "review");
    assert_eq!(w.post(&status, json!({ "status": "open" })).await.0, OK);
    assert_eq!(rows(&w.board("").await), ["Serve at our stall"]);

    // Someone interested: the partner sees who, and asks for the contact with a reason.
    let (_, token) = w.freelancer("Asha Rao", "asha@mail.in", json!({})).await;
    w.out(&format!("/gigs/{gig}/interest"), json!({ "token": token }))
        .await;
    let now = state().await;
    assert_eq!(now["interests"][0]["name"], "Asha Rao");
    let mut seen = now.clone();
    seen["email"] = Value::Null;
    no_contact(&seen, "asha@mail.in");
    let interest = now["interests"][0]["id"].clone();
    let ask = |reason: &str| json!({ "action": "contact", "post": "p1", "interest": interest, "reason": reason });
    let no = w.partner(PARTNER, ask("")).await;
    assert!(no["fields"]["reason"].is_string(), "{no}");
    let yes = w.partner(PARTNER, ask("To talk about the stall")).await;
    assert_eq!(yes["ok"], true);
    assert!(!said(&yes).contains("98765"));
    let letters = w.h.told("website.notices.created").await;
    let letter = letters.last().unwrap();
    assert_eq!(
        (&letter["email"], &letter["secret"]),
        (&json!(PARTNER), &json!(true))
    );
    assert!(letter["message"].as_str().unwrap().contains(PHONE));
    let log = w.call(&w.admin, Method::GET, "/gig-contacts", None).await.1;
    assert_eq!(log["items"][0]["by"], PARTNER);

    // The team opens the partner's contact the same way.
    let body = Some(json!({ "gig": gig, "reason": "To ask about the pay" }));
    let (s, b) = w.call(&w.admin, Method::POST, "/gig-contacts", body).await;
    assert_eq!((s, &b["phone"]), (OK, &json!(PARTNER_PHONE)));

    // Whoever the team blocks is gone from the partner's list at once.
    let who = now["interests"][0]["freelancer"].as_str().unwrap();
    let path = format!("/freelancers/{who}/block");
    for (blocked, left) in [(true, 0), (false, 1)] {
        let body = Some(json!({ "blocked": blocked }));
        assert_eq!(w.call(&w.admin, Method::POST, &path, body).await.0, OK);
        assert_eq!(
            rows(&json!({ "items": state().await["interests"] })).len(),
            left
        );
    }

    // Nobody else's post, and no action this portal does not know.
    for (who, action) in [("other@partner.in", "close"), (PARTNER, "sell")] {
        let no = w
            .partner(who, json!({ "action": action, "post": "p1" }))
            .await;
        assert_eq!(no["ok"], false, "{action}");
    }
    let before = w.h.told(STATE).await.len();
    for broken in [json!({ "post": "" }), json!({ "action": 5 })] {
        w.partner(PARTNER, broken).await;
    }
    assert_eq!(w.h.told(STATE).await.len(), before);

    w.partner(PARTNER, json!({ "action": "close", "post": "p1" }))
        .await;
    assert_eq!(state().await["status"], "closed");
    // A closed one is mended without opening it.
    w.partner(PARTNER, save.clone()).await;
    assert_eq!(state().await["status"], "closed");
    // Nor does it get past the review that way.
    assert_eq!(w.partner(PARTNER, reopen).await["ok"], true);
    assert_eq!(state().await["status"], "review");
    assert!(rows(&w.board("").await).is_empty());
    w.partner(PARTNER, save.clone()).await;
    assert_eq!(state().await["status"], "review");
    w.partner(PARTNER, json!({ "action": "delete", "post": "p1" }))
        .await;
    assert_eq!(state().await["status"], "deleted");
    assert_eq!(w.left("_gig_posters").await, 0);
    for action in ["save", "close"] {
        let mut again = save.clone();
        again["action"] = json!(action);
        let no = w.partner(PARTNER, again).await;
        assert_eq!(no["problem"], "This gig is not there any more.");
    }

    // Without a review the post is open at once, and there are only so many.
    let kinds = w.get("/gig-setup").await.1["setup"]["categories"].clone();
    w.gig_setup(json!({ "partnerPosts": "publish", "categories": kinds, "alertEmail": "" }))
        .await;
    for n in 0..21 {
        let mut one = save.clone();
        one["post"] = json!(format!("n{n}"));
        one["name"] = json!(" ");
        let answer = w.partner(PARTNER, one).await;
        assert_eq!(answer["ok"], n < 20, "{n}: {answer}");
    }
    let (_, list) = w.get("/gigs").await;
    assert_eq!(list["numbers"]["open"], 20);
    assert_eq!(list["rows"][0]["gig"]["values"]["poster"], "A partner");
    // Opening a closed one again counts too.
    for (action, post, ok) in [
        ("close", "n0", true),
        ("save", "n21", true),
        ("reopen", "n0", false),
        ("close", "n21", true),
        ("reopen", "n0", true),
    ] {
        let mut one = save.clone();
        (one["action"], one["post"]) = (json!(action), json!(post));
        let answer = w.partner(PARTNER, one).await;
        assert_eq!(answer["ok"], ok, "{action} {post}: {answer}");
    }
    w.h.drop().await;
}

#[tokio::test]
async fn another_organization_sees_nothing() {
    let w = world_with(true).await;
    w.gig_setup(json!({ "partnerPosts": "publish" })).await;
    let gig = w.gig(json!({})).await;
    let (id, token) = w.freelancer("Asha Rao", "asha@mail.in", json!({})).await;
    w.out(&format!("/gigs/{gig}/interest"), json!({ "token": token }))
        .await;
    let body = Some(json!({ "freelancer": id, "reason": "To call her" }));
    w.call(&w.admin, Method::POST, "/gig-contacts", body).await;

    w.h.send(org_event("other", 1, "Other")).await;
    w.h.send(member_event(
        "other",
        "boss@other.com",
        "admin",
        &["website"],
        1,
    ))
    .await;
    let boss = sso("boss@other.com", false);
    let there = |method: Method, path: String, body: Option<Value>| {
        let (w, boss) = (&w, &boss);
        async move {
            let path = format!("/api/o/other{path}");
            w.h.call(method, &path, body, Some(boss)).await
        }
    };
    for (path, list) in [
        ("/gigs", "rows"),
        ("/freelancers", "items"),
        ("/gig-contacts", "items"),
    ] {
        let (s, b) = there(Method::GET, path.into(), None).await;
        assert_eq!((s, &b[list]), (OK, &json!([])), "{path}");
    }
    let (_, b) = there(Method::GET, "/gigs".into(), None).await;
    assert_eq!(b["numbers"]["freelancers"], 0);
    assert_eq!(b["numbers"]["interests"], 0);
    assert_eq!(b["setup"]["categories"], json!([]));
    let reveal = json!({ "freelancer": id, "reason": "To call her" });
    let values = json!({ "values": {} });
    for (method, path, body) in [
        (Method::GET, format!("/gigs/{gig}/interests"), None),
        (Method::PUT, format!("/gigs/{gig}"), Some(values)),
        (Method::DELETE, format!("/gigs/{gig}"), None),
        (
            Method::POST,
            format!("/gigs/{gig}/status"),
            Some(json!({ "status": "closed" })),
        ),
        (Method::POST, "/gig-contacts".into(), Some(reveal)),
        (
            Method::POST,
            format!("/freelancers/{id}/block"),
            Some(json!({ "blocked": true })),
        ),
        (Method::DELETE, format!("/freelancers/{id}"), None),
    ] {
        let (s, b) = there(method, path.clone(), body).await;
        assert_eq!(s, MISSING, "{path}: {b}");
    }
    // No strangers and no members of one organization in the other; a private link works only at home.
    let (s, _) =
        w.h.call(Method::GET, "/api/o/acme/gigs", None, Some(&boss))
            .await;
    assert!(s == FORBIDDEN || s == MISSING, "{s}");
    let open = Some(json!({ "values": { "open": true } }));
    assert_eq!(there(Method::PUT, "/gig-setup".into(), open).await.0, OK);
    let body = json!({ "token": token });
    for path in ["me", "me/withdraw"] {
        let path = format!("/api/public/o/other/freelancers/{path}");
        assert_eq!(w.h.post(&path, body.clone()).await.0, MISSING);
    }
    let (_, b) = w.h.get("/api/public/o/other/gigs").await;
    assert_eq!(b["items"], json!([]));
    assert_eq!(w.get("/freelancers").await.1["total"], 1);
    w.h.drop().await;
}

#[tokio::test]
async fn public_forms_are_limited_and_ask_the_sum() {
    let w = world_with(true).await;
    w.gig_setup(json!({})).await;
    let path = format!("/api/public/o/{ORG}/freelancers/link");
    let mut last = OK;
    for _ in 0..6 {
        let body = Some(json!({ "email": "a@mail.in" }));
        let from = [("x-real-ip", "10.9.9.9")];
        last =
            w.h.call_with(Method::POST, &path, body, None, &from)
                .await
                .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    w.seed("form-settings", json!({ "askQuestion": true }))
        .await;
    assert_eq!(w.board("").await["asksQuestion"], true);
    let (s, b) = w
        .out("/freelancers", person("Asha Rao", "asha@mail.in"))
        .await;
    assert_eq!(s, REFUSED);
    assert!(b["fields"]["answer"].is_string(), "{b}");
    w.h.drop().await;
}

#[tokio::test]
async fn the_tools_do_what_the_pages_do() {
    let w = world_with(true).await;
    let mut c = w.h.mcp_as(ORG, ADMIN, true).await;
    let kinds = json!([{ "name": "Photo", "roles": ["Photographer"] }]);
    let set = tool(
        &mut c,
        "save_gig_setup",
        json!({ "open": true, "categories": kinds }),
    )
    .await;
    assert_eq!(set["categories"][0]["id"], "photo");
    let got = tool(&mut c, "get_gig_setup", json!({})).await;
    assert_eq!(got["open"], true);
    let values = json!({ "title": "Shoot our fair", "category": "photo", "roles": ["Photographer"], "city": "Pune" });
    let gig = tool(&mut c, "save_gig", json!({ "values": values })).await;
    let gig = gig["id"].clone();
    let longer = json!({ "gig": gig, "values": { "area": "Baner" } });
    assert_eq!(
        tool(&mut c, "save_gig", longer).await["values"]["area"],
        "Baner"
    );
    let (id, token) = w.freelancer("Asha Rao", "asha@mail.in", json!({})).await;
    let tap = format!("/gigs/{}/interest", gig.as_str().unwrap());
    w.out(&tap, json!({ "token": token })).await;
    let list = tool(&mut c, "list_gigs", json!({})).await;
    assert_eq!(list["numbers"]["interests"], 1);
    let who = tool(&mut c, "list_gig_interests", json!({ "gig": gig })).await;
    assert_eq!(rows(&who), ["Asha Rao"]);
    no_contact(&who, "asha@mail.in");
    let found = tool(&mut c, "find_freelancers", json!({ "q": "drone" })).await;
    assert_eq!(rows(&found), ["Asha Rao"]);
    no_contact(&found, "asha@mail.in");

    let ask = json!({ "freelancer": id, "reason": "To call her about the fair" });
    let everyone = json!({ "keys": [], "connections": [], "settings": [{ "org": ORG, "who": "everyone", "version": 1 }] });
    let kind = "mcp.access.snapshot";
    w.h.send(Envelope::new(kind, "mcp", "", "", 0, everyone))
        .await;
    let mut m = w.h.mcp_as(ORG, MEMBER, true).await;
    for (name, args) in [
        ("show_gig_contact", ask.clone()),
        ("list_contact_views", json!({})),
        (
            "block_freelancer",
            json!({ "freelancer": id, "blocked": true }),
        ),
        ("save_gig_setup", json!({ "open": false })),
    ] {
        let no = call(&mut m, name, agreed(name, args)).await;
        assert!(no.is_err(), "{name}: {no:?}");
    }
    let seen = tool(&mut c, "show_gig_contact", ask).await;
    assert_eq!(seen["phone"], PHONE);
    let log = tool(&mut c, "list_contact_views", json!({})).await;
    assert_eq!(log["items"][0]["by"], ADMIN);
    let block = json!({ "freelancer": id, "blocked": true });
    tool(&mut c, "block_freelancer", block).await;
    let shut = json!({ "gig": gig, "status": "closed" });
    let shut = tool(&mut c, "set_gig_status", shut).await;
    assert_eq!(shut["values"]["status"], "closed");
    tool(&mut c, "delete_gig", json!({ "gig": gig })).await;
    let list = tool(&mut c, "list_gigs", json!({})).await;
    assert_eq!(list["numbers"]["total"], 0);
    w.h.drop().await;
}
