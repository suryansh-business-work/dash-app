use super::ui::*;
use super::*;
use serde_json::json;

fn form_screen() -> Screen {
    Screen::new(
        "ticket-new",
        "New ticket",
        column([
            text("Open a ticket", "title"),
            text_field("form.subject", "Subject", "form.errors", "subject"),
            select(
                "form.priority",
                "Priority",
                &[("normal", "Normal"), ("high", "High")],
                "form.errors",
                "priority",
            ),
            submit(
                "Send",
                "form.busy",
                Some(Condition::not_empty("form.subject")),
                vec![
                    Action::request(
                        "POST",
                        "/api/o/acme/client/tickets",
                        Some(json!({ "subject": signal("form.subject"), "priority": signal("form.priority") })),
                    )
                    .with(
                        "form.busy",
                        Some("form.errors"),
                        vec![
                            Action::emit("ticket.created", Some(event(Some("id")))),
                            Action::navigate("support"),
                        ],
                    ),
                ],
            ),
        ]),
    )
    .state("form.subject", "")
    .state("form.priority", "normal")
    .state("form.busy", false)
    .state("form.errors", json!({}))
    .on("org.changed", vec![Action::Reload])
}

#[test]
fn a_well_formed_screen_passes_and_serializes_to_the_shared_format() {
    let s = form_screen();
    assert_eq!(check(&s), Vec::<String>::new());
    let v = s.json();
    assert_eq!(v["schema"], 1);
    assert_eq!(v["root"]["type"], "column");
    assert_eq!(v["root"]["children"][1]["bind"], "form.subject");
    let button = &v["root"]["children"][3];
    assert_eq!(
        button["enabledWhen"],
        json!({ "signal": "form.subject", "op": "notEmpty" })
    );
    let req = &button["onClick"][0];
    assert_eq!(req["type"], "request");
    assert_eq!(req["method"], "POST");
    assert_eq!(req["body"]["subject"], "$signal:form.subject");
    assert_eq!(req["busy"], "form.busy");
    assert_eq!(req["errors"], "form.errors");
    assert!(req.get("into").is_none());
    assert!(req.get("onError").is_none());
    assert_eq!(
        req["onSuccess"][0],
        json!({ "type": "emit", "signal": "ticket.created", "value": "$event.id" })
    );
    assert_eq!(v["on"]["org.changed"], json!([{ "type": "reload" }]));
    // The JSON reads back into the same screen.
    let back: Screen = serde_json::from_value(v).unwrap();
    assert_eq!(back, s);
}

#[test]
fn every_action_serializes_with_its_type_and_camel_case_fields() {
    let all = vec![
        Action::navigate("project/1"),
        Action::Back,
        Action::Reload,
        Action::request("GET", "/api/x", None),
        Action::emit("a", None),
        Action::set("s", 1),
        Action::toast("Saved", tone::SUCCESS),
        Action::OpenUrl {
            url: "https://x".into(),
        },
        Action::SwitchOrg { org: "acme".into() },
        Action::confirm("Sure?", "", "Yes", vec![Action::Back]),
        Action::share("Green tea", "/shop/acme/p/tea"),
    ];
    let v = serde_json::to_value(&all).unwrap();
    let kinds: Vec<&str> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        all.iter().map(Action::kind).collect::<Vec<_>>(),
        "serde tags match kind()"
    );
    assert_eq!(v[8], json!({ "type": "switchOrg", "org": "acme" }));
    assert_eq!(
        v[9],
        json!({ "type": "confirm", "title": "Sure?", "confirmLabel": "Yes", "then": [{ "type": "back" }] })
    );
    assert_eq!(v[7], json!({ "type": "openUrl", "url": "https://x" }));
    assert_eq!(
        v[10],
        json!({ "type": "share", "text": "Green tea", "url": "/shop/acme/p/tea" })
    );
    // `with` leaves non-requests alone.
    assert_eq!(Action::Back.with("b", None, vec![]), Action::Back);
}

#[test]
fn nodes_set_maybe_and_remove_properties() {
    let n = Node::new("card")
        .set("title", "A")
        .maybe("subtitle", None::<String>)
        .maybe("hint", Some("h"))
        .set("title", Value::Null)
        .id("c1");
    assert_eq!(n.kind(), "card");
    assert!(n.get("title").is_none());
    assert!(n.get("subtitle").is_none());
    assert_eq!(n.get("hint"), Some(&json!("h")));
    assert_eq!(n.get("id"), Some(&json!("c1")));
    assert!(n.child_nodes().is_empty());
    let parent = row([n.clone(), badge("Live", tone::SUCCESS)]);
    assert_eq!(parent.child_nodes().len(), 2);
    assert_eq!(parent.child_nodes()[0], n);
    // A `children` that is not a list is left alone by child().
    let odd = Node::new("column").set("children", "x").child(divider());
    assert_eq!(odd.get("children"), Some(&json!("x")));
    assert_eq!(Node(Map::new()).kind(), "");
}

#[test]
fn every_builder_makes_a_known_component() {
    let nodes = vec![
        column([]),
        row([]),
        grid(200, []),
        card(Some("t"), []),
        section("s", []),
        text("t", "body"),
        badge("b", tone::INFO),
        image("/api/o/acme/files/f1", "The front door"),
        qr("https://a.example/t/1", "Scan to follow"),
        kpi("Open", "3", Some("tickets".into())),
        progress(1.7, None),
        key_values([("a".to_owned(), "b".to_owned())]),
        chart(
            "bar",
            vec!["Jan".into()],
            vec![("Won".into(), vec![1.0])],
            "currency",
        ),
        funnel([("Leads".to_owned(), 10.0, Some("100%".to_owned()))]),
        timeline([json!({ "title": "Kick-off", "done": true })]),
        list("l", "/api/x", json!({}), "Nothing yet", &["x.changed"]),
        text_field("a", "A", "e", "a"),
        select("a", "A", &[("x", "X")], "e", "a"),
        capture(
            "photo",
            "a.photo",
            "Take a photo",
            "/api/o/acme/files",
            "a.errors",
            "photo",
        ),
        button("Go", "secondary", vec![]),
        tabs("tab", &[("a", "A")]),
        chat("/api/c", None, &["c".into()]),
        banner("b", tone::WARNING),
        empty("Nothing", "yet"),
        divider(),
        link("More", vec![Action::navigate("x")]),
    ];
    let kinds: Vec<&str> = nodes.iter().map(Node::kind).collect();
    assert_eq!(kinds, KNOWN_TYPES);
    assert_eq!(
        nodes[10].get("value"),
        Some(&json!(1.0)),
        "progress is clamped"
    );
    assert_eq!(nodes[21].get("send"), None);
    assert_eq!(
        chat("/api/c", Some(("/api/c/send", "msg")), &[]).get("send"),
        Some(&json!({ "url": "/api/c/send", "bind": "msg", "busy": "msg.busy" }))
    );
    assert_eq!(
        search("q", "Search"),
        json!({ "bind": "q", "placeholder": "Search" })
    );
    assert_eq!(
        filter("s", "Status", &[("", "All")]),
        json!({ "bind": "s", "label": "Status", "options": [{ "value": "", "label": "All" }] })
    );
    assert_eq!(event(None), json!("$event"));
}

#[test]
fn the_check_finds_every_kind_of_mistake() {
    let s = Screen::new(
        "bad",
        "Bad",
        column([
            Node::new("hologram").id("x"),
            text("t", "body").id("x"),
            text_field("undeclared", "A", "errs", "a"),
            list(
                "l",
                "https://evil.example/list",
                json!({ "q": signal("nope") }),
                "",
                &[],
            )
            .set("search", search("q2", "Search"))
            .set("filters", json!([{ "bind": "f" }])),
            chat("/api/c", Some(("/api/c", "m")), &[]),
            button(
                "Go",
                "primary",
                vec![
                    Action::navigate(" "),
                    Action::request("PATCH", "/elsewhere", Some(json!([signal("b1")]))).with(
                        "b2",
                        Some("e2"),
                        vec![
                            Action::set("s1", signal("s2")),
                            Action::emit(" ", Some(signal("s3"))),
                        ],
                    ),
                    Action::confirm("?", "", "OK", vec![Action::navigate("")]),
                ],
            )
            .set(
                "enabledWhen",
                json!({ "any": [{ "signal": "c1" }], "not": { "signal": "c2" } }),
            ),
            text("v", "body").set("visibleWhen", json!({ "op": 5 })),
            button("Broken", "text", vec![]).set("onClick", json!([{ "type": "warp" }])),
            card(None, []).set("actions", json!([{ "type": "button", "busy": "b3" }])),
        ]),
    )
    .state("errs", json!({}))
    .on("", vec![Action::navigate("")]);
    let p = check(&s);
    let has = |needle: &str| p.iter().any(|x| x.contains(needle));
    assert!(has("hologram): unknown component type"), "{p:#?}");
    assert!(has("the id `x` is used twice"));
    for name in [
        "undeclared",
        "nope",
        "q2",
        "f",
        "m",
        "m.busy",
        "b1",
        "b2",
        "e2",
        "s1",
        "s2",
        "s3",
        "c1",
        "c2",
        "b3",
    ] {
        assert!(
            has(&format!("the signal `{name}` is not declared")),
            "{name}: {p:#?}"
        );
    }
    assert!(has("`https://evil.example/list` is not a path"));
    assert!(has("`/elsewhere` is not a path"));
    assert!(has("method `PATCH`"));
    assert!(has("empty route"));
    assert!(has("empty signal name"));
    assert!(has("visibleWhen: invalid type"));
    assert!(has("onClick: unknown variant `warp`"));
    assert!(has("an `on` entry has no signal name"));
    assert!(has("on.[0](navigate): empty route"));
    assert!(has("then[0](navigate): empty route"));
}

#[test]
fn pictures_and_codes_are_checked() {
    let problems = |n: Node| check(&Screen::new("s", "S", n));
    for fine in [
        image("https://cdn.example/a.jpg", "A cake")
            .set("ratio", 1.5)
            .set("fit", "contain"),
        image("/api/o/acme/files/f1", "A cake").set("fit", "cover"),
        qr("a".repeat(QR_MAX), "Scan me"),
    ] {
        assert_eq!(problems(fine), Vec::<String>::new());
    }
    for url in [
        "",
        "http://a.example/a.jpg",
        "tel:+911",
        "//a.example/a.jpg",
        "/files/a.jpg",
        "data:image/png;base64,AA",
    ] {
        let p = problems(image(url, "A cake"));
        assert!(p.len() == 1 && p[0].contains("is neither https"), "{p:?}");
    }
    for (bad, words) in [
        (image("/api/a", " "), "`alt` is missing"),
        (image("/api/a", "A").set("ratio", 0), "`ratio`"),
        (image("/api/a", "A").set("ratio", "4:3"), "`ratio`"),
        (image("/api/a", "A").set("fit", "fill"), "`fit`"),
        (qr("", "Scan me"), "`text` is missing"),
        (qr("a", ""), "`label` is missing"),
        (qr("a".repeat(301), "Scan me"), "300 bytes of text, not 301"),
        (qr("क".repeat(101), "Scan me"), "not 303"),
    ] {
        let p = problems(bad);
        assert!(p.len() == 1 && p[0].contains(words), "{words}: {p:?}");
    }
}

#[test]
fn conditions_list_their_signals() {
    let c = Condition {
        any: Some(vec![Condition::truthy("a")]),
        not: Some(Box::new(Condition::falsy("b"))),
        ..Condition::all(vec![Condition::eq("c", 1), Condition::ne("d", "x")])
    };
    assert_eq!(c.signals(), vec!["c", "d", "a", "b"]);
    assert_eq!(
        serde_json::to_value(Condition::truthy("a")).unwrap(),
        json!({ "signal": "a" })
    );
    let back: Condition = serde_json::from_value(json!({ "signal": "a" })).unwrap();
    assert_eq!(back.op, "truthy");
}

#[test]
fn list_pages_and_items_use_the_shared_field_names() {
    let item = ListItem {
        id: "p1".into(),
        title: "Website".into(),
        badge: Some(Badge::new("Live", tone::SUCCESS)),
        on_click: vec![Action::navigate("project/p1")],
        ..ListItem::default()
    };
    let page = list_page(vec![item], 41, 2, 20);
    assert_eq!(page["pageSize"], 20);
    assert_eq!(page["total"], 41);
    assert_eq!(page["items"][0]["onClick"][0]["route"], "project/p1");
    assert!(page["items"][0].get("subtitle").is_none());
    assert!(page["items"][0].get("meta").is_none());
}

#[test]
fn a_form_declares_what_its_request_uses() {
    let go = Action::send(
        "POST",
        "/api/go",
        json!({ "a": signal("f.a") }),
        "f",
        vec![Action::Reload],
    );
    let root = || button("Go", "primary", vec![go.clone()]);
    let s = Screen::new("f", "F", root()).form("f", &[("a", json!(1))]);
    let sent = s.checked().unwrap();
    assert_eq!(
        sent["state"],
        json!({ "f.a": 1, "f.busy": false, "f.errors": {} })
    );
    assert_eq!(sent["root"]["onClick"][0]["busy"], "f.busy");
    let wrong = Screen::new("f", "F", root()).checked().unwrap_err();
    assert!(
        wrong.starts_with("screen f is invalid") && wrong.contains("`f.a`"),
        "{wrong}"
    );
}

#[test]
fn a_screen_may_load_itself_again() {
    let s = || Screen::new("s", "S", text("Now", "body"));
    assert_eq!(s().json().get("refresh"), None);
    assert_eq!(s().every(15).checked().unwrap()["refresh"], 15);
    let wrong = s().every(1).checked().unwrap_err();
    assert!(wrong.contains("5 to 300 seconds"), "{wrong}");
}

#[test]
fn a_screen_says_where_it_leads() {
    use crate::testing::{Link, follow, links};
    let go = |to: &str| Action::navigate(to);
    let ask = Action::confirm("Sure?", "", "Yes", vec![go("asked")]);
    let send = Action::send(
        "POST",
        "/api/x",
        json!({}),
        "f",
        vec![go("sent"), go("$event.route")],
    );
    let all = list(
        "all",
        "/api/o/a/all",
        json!({ "q": signal("f.q"), "to": "one" }),
        "None",
        &[],
    );
    let root = column([
        button("A", "primary", vec![ask]),
        button("B", "primary", vec![send]),
        all,
    ]);
    let sent = Screen::new("s", "S", root)
        .form("f", &[("q", json!("ida"))])
        .checked()
        .unwrap();
    let list = "/api/o/a/all?page=1&pageSize=25&q=ida&to=one";
    let to = |r: &str| Link::Screen(r.into());
    let found: Vec<Link> = links(&sent).into_iter().collect();
    assert_eq!(found, [to("asked"), to("sent"), Link::List(list.into())]);

    let opened = std::cell::Cell::new(0);
    let open = async |_: &Link| {
        opened.set(opened.get() + 1);
        sent.clone()
    };
    let mut walk = std::pin::pin!(follow(&["home"], |r| r == "sent", open));
    let mut now = std::task::Context::from_waker(std::task::Waker::noop());
    let std::task::Poll::Ready(seen) = walk.as_mut().poll(&mut now) else {
        panic!("nothing to wait for")
    };
    assert!(seen.contains(&to("home")) && !seen.contains(&to("sent")));
    assert_eq!(seen.len(), 3);
    assert_eq!(opened.get(), 3, "each once");
}

#[test]
fn what_is_shared_has_words_and_a_page_that_opens_outside_the_app() {
    let problems = |text: &str, url: &str| {
        let press = vec![Action::share(text, url)];
        let screen = Screen::new("s", "S", ui::button("Share", "text", press));
        check(&screen.state("link", "")).len()
    };
    for url in [
        "/shop/acme/p/tea",
        "https://acme.in/tea",
        "$event.url",
        "$signal:link",
    ] {
        assert_eq!(problems("Green tea", url), 0, "{url}");
    }
    for url in [
        "",
        "/api/public/x",
        "//evil.example",
        "http://acme.in",
        "$signal:other",
    ] {
        assert_eq!(problems("Green tea", url), 1, "{url}");
    }
    assert_eq!(problems(" ", "/shop"), 1);
}
