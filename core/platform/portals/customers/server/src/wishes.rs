//! What a customer wants to hear, and on which channel (`profile/messages`): a switch for each channel, and one for each
//! kind of message on it. Every message of this portal goes by them ([`reach`]); a code to sign in is always sent.

use crate::kit::{Get, Values};
use crate::screens::{Page, own_change, switch};
use dashapp_sdui::ui::{card, column, section, submit, text, text_field};
use dashapp_sdui::{Action, Node, Screen, signal, tone};
use portal_engine::records::RecordView;
use serde_json::json;

/// A channel as messages name it, the switch of it on a customer, where it goes, and its name.
const CHANNELS: [(&str, &str, &str, &str); 3] = [
    ("whatsapp", "whatsapp", "phone", "WhatsApp"),
    ("email", "emails", "email", "Email"),
    ("sms", "sms", "phone", "SMS"),
];

/// The kinds of messages a customer can switch off.
const KINDS: [(&str, &str); 5] = [
    ("points", "Your points"),
    ("reward", "Vouchers"),
    ("birthday", "Birthday wishes"),
    ("reply", "Answers to your feedback"),
    ("offer", "Offers"),
];

/// Whether a switch is on. SMS is only on for those who asked for it, everything else until it is switched off.
pub fn on(c: &Values, key: &str) -> bool {
    if key == "sms" {
        c.yes(key)
    } else {
        c.get(key) != Some(&json!(false))
    }
}

/// Where a customer hears about something: the first channel that is known, on, and not switched off for this kind.
pub fn reach(c: &Values, kind: &str) -> Option<(&'static str, String)> {
    if kind == "offer" && !on(c, "marketing") {
        return None;
    }
    let muted = c.list("muted");
    let fits = |(channel, key, to, _): &&(&str, &str, &str, &str)| {
        on(c, key) && !c.s(to).is_empty() && !muted.contains(&format!("{kind}-{channel}"))
    };
    let found = CHANNELS.iter().find(fits);
    found.map(|(channel, _, to, _)| (*channel, c.s(to).to_owned()))
}

/// `profile/messages`.
pub fn screen(p: &Page<'_>) -> Screen {
    let c = &p.who.values;
    let mut channels: Vec<Node> = CHANNELS
        .iter()
        .map(|(_, key, _, name)| switch(p, name, on(c, key), &json!({ (*key): !on(c, key) })))
        .collect();
    channels.push(text("The code to sign in is always sent.", "caption"));
    let mut parts = vec![
        section("How we may write to you", channels),
        switch(
            p,
            "Offers",
            on(c, "marketing"),
            &json!({ "marketing": !on(c, "marketing") }),
        ),
    ];
    let open = CHANNELS.iter().filter(|(_, key, _, _)| on(c, key));
    let cards = open.map(|(channel, _, _, name)| kinds(p, channel, name));
    parts.push(section("What we may write about", cards));
    parts.push(card(
        Some("Fewer messages?"),
        [
            text(
                "Tell us why, if you like. It helps us to write less.",
                "caption",
            ),
            text_field("me.optOut", "Why", "me.errors", "optOut").set("multiline", true),
            submit(
                "Send",
                "me.busy",
                None,
                vec![own_change(
                    p,
                    json!({ "optOut": signal("me.optOut") }),
                    vec![Action::toast("Thank you", tone::SUCCESS)],
                )],
            ),
        ],
    ));
    Screen::new("customer-messages", "Messages", column(parts))
        .form("me", &[("optOut", json!(c.s("optOut")))])
}

/// The kinds of messages on one channel, each with its switch.
fn kinds(p: &Page<'_>, channel: &str, name: &str) -> Node {
    let muted = p.who.values.list("muted");
    let rows = KINDS.iter().map(|(kind, label)| {
        let one = format!("{kind}-{channel}");
        let quiet = muted.contains(&one);
        let mut next: Vec<String> = muted.iter().filter(|m| **m != one).cloned().collect();
        if !quiet {
            next.push(one);
        }
        switch(p, label, !quiet, &json!({ "muted": next }))
    });
    card(Some(name), rows.collect::<Vec<_>>())
}

/// After two records of one person were joined: what was switched off on either stays off.
pub fn joined(keep: &RecordView, gone: &RecordView) -> Values {
    let mut v = Values::new();
    for key in ["marketing", "whatsapp", "emails", "tracking"] {
        let both = on(&keep.values, key) && on(&gone.values, key);
        v.insert(key.to_owned(), json!(both));
    }
    let mut muted = keep.list("muted");
    muted.extend(gone.list("muted"));
    muted.sort();
    muted.dedup();
    v.insert("muted".to_owned(), json!(muted));
    v
}

#[cfg(test)]
mod tests {
    use super::reach;
    use crate::kit::vals;
    use serde_json::{Value, json};

    #[test]
    fn a_message_takes_the_first_open_channel() {
        let to = |more: Value, kind: &str| {
            let mut c = vals(json!({ "phone": "9876543210", "email": "ida@x.test" }));
            c.extend(vals(more));
            reach(&c, kind).map(|(channel, _)| channel)
        };
        assert_eq!(to(json!({}), "points"), Some("whatsapp"));
        assert_eq!(to(json!({ "whatsapp": false }), "points"), Some("email"));
        let quiet = json!({ "muted": ["points-whatsapp"] });
        assert_eq!(to(quiet.clone(), "points"), Some("email"));
        assert_eq!(to(quiet, "reply"), Some("whatsapp"));
        let no = json!({ "whatsapp": false, "emails": false });
        assert_eq!(to(no, "points"), None, "nobody gets SMS who did not ask");
        let sms = json!({ "whatsapp": false, "emails": false, "sms": true });
        assert_eq!(to(sms, "points"), Some("sms"));
        assert_eq!(to(json!({ "marketing": false }), "offer"), None);
        assert_eq!(to(json!({ "email": "", "whatsapp": false }), "reply"), None);
    }
}
