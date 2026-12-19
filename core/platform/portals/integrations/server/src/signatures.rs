//! Is a post to a connection's address really from its provider? Each signs in its own way. The address itself
//! already holds a secret, so a provider that cannot sign, or whose key is not in the connection, is `Unchecked`;
//! a wrong or missing signature where one is due is `Bad` and the post is refused.

use crate::store::Conn;
use axum::http::HeaderMap;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use jsonwebtoken::{Algorithm, DecodingKey, crypto};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signature {
    Ok,
    Unchecked,
    Bad,
}

impl Signature {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Unchecked => "unchecked",
            Self::Bad => "bad",
        }
    }

    fn of(ok: bool) -> Self {
        if ok { Self::Ok } else { Self::Bad }
    }
}

/// What came in, as far as signatures cover it.
pub struct Post<'a> {
    /// The address the provider was given, without a query.
    pub url: &'a str,
    pub headers: &'a HeaderMap,
    pub body: &'a [u8],
    /// The fields of a form or a query, in the order they came.
    pub fields: &'a [(String, String)],
}

impl Post<'_> {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .trim()
    }

    fn field(&self, name: &str) -> &str {
        self.fields
            .iter()
            .find(|(k, _)| k == name)
            .map_or("", |(_, v)| v)
    }
}

/// Compares without telling by its time how much was right.
pub fn same(a: &str, b: &str) -> bool {
    Sha256::digest(a.as_bytes()) == Sha256::digest(b.as_bytes())
}

pub fn hmac256(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    for p in parts {
        mac.update(p);
    }
    mac.finalize().into_bytes().to_vec()
}

/// SHA-1 (RFC 3174): Twilio still signs with it, and no library here has it.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0_u32; 80];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..20 => ((b & c) | (!b & d), 0x5A82_7999),
                20..40 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..60 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6_u32),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0_u8; 20];
    for (o, x) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *o = x.to_be_bytes();
    }
    out
}

fn hmac1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k = [0_u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |x: u8, rest: &[u8]| {
        let mut m: Vec<u8> = k.iter().map(|b| b ^ x).collect();
        m.extend_from_slice(rest);
        sha1(&m)
    };
    pad(0x5c, &pad(0x36, data))
}

/// The fields sorted by name, each name right before its value (Twilio's way).
fn sorted(fields: &[(String, String)]) -> String {
    let mut all: Vec<&(String, String)> = fields.iter().collect();
    all.sort();
    all.iter().map(|(k, v)| format!("{k}{v}")).collect()
}

fn pem(label: &str, key: &str) -> String {
    let body: String = key
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .flat_map(|l| l.chars().filter(|c| !c.is_whitespace()))
        .collect();
    format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n")
}

/// The two numbers of an ECDSA P-256 signature, from ASN.1 to the 64 bytes `verify` wants.
fn ecdsa_raw(der: &[u8]) -> Option<[u8; 64]> {
    let mut out = [0_u8; 64];
    let (&[0x30, _], mut rest) = der.split_first_chunk::<2>()? else {
        return None;
    };
    for half in out.as_chunks_mut::<32>().0 {
        let (&[0x02, len], tail) = rest.split_first_chunk::<2>()? else {
            return None;
        };
        let (n, tail) = tail.split_at_checked(usize::from(len))?;
        let n = &n[n.iter().position(|b| *b != 0).unwrap_or(n.len())..];
        half.get_mut(32_usize.checked_sub(n.len())?..)?
            .copy_from_slice(n);
        rest = tail;
    }
    rest.is_empty().then_some(out)
}

/// SendGrid signs the time and the body with its own key; the connection holds the public half.
fn sendgrid(key: &str, p: &Post) -> bool {
    let time = p.header("x-twilio-email-event-webhook-timestamp");
    let Some(raw) = STANDARD
        .decode(p.header("x-twilio-email-event-webhook-signature"))
        .ok()
        .and_then(|der| ecdsa_raw(&der))
    else {
        return false;
    };
    let Ok(key) = DecodingKey::from_ec_pem(pem("PUBLIC KEY", key).as_bytes()) else {
        return false;
    };
    let signed = [time.as_bytes(), p.body].concat();
    crypto::verify(
        &URL_SAFE_NO_PAD.encode(raw),
        &signed,
        &key,
        Algorithm::ES256,
    )
    .unwrap_or(false)
}

fn postal(key: &str, p: &Post) -> bool {
    let Ok(sig) = STANDARD.decode(p.header("x-postal-signature-256")) else {
        return false;
    };
    let Ok(key) = DecodingKey::from_rsa_pem(pem("PUBLIC KEY", key).as_bytes()) else {
        return false;
    };
    crypto::verify(&URL_SAFE_NO_PAD.encode(sig), p.body, &key, Algorithm::RS256).unwrap_or(false)
}

/// Resend (Svix): `<id>.<time>.<body>` signed with the part of the secret after `whsec_`; several may be sent.
fn resend(secret: &str, p: &Post) -> bool {
    let Ok(key) = STANDARD.decode(secret.trim_start_matches("whsec_")) else {
        return false;
    };
    let due = STANDARD.encode(hmac256(
        &key,
        &[
            p.header("svix-id").as_bytes(),
            b".",
            p.header("svix-timestamp").as_bytes(),
            b".",
            p.body,
        ],
    ));
    p.header("svix-signature")
        .split_whitespace()
        .filter_map(|s| s.strip_prefix("v1,"))
        .any(|s| same(s, &due))
}

/// Mailgun signs a time and a token inside the body.
fn mailgun(key: &str, body: &[u8]) -> bool {
    let v: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let s = |k: &str| crate::oauth::value_str(&v["signature"][k]);
    let due = hex::encode(hmac256(
        key.as_bytes(),
        &[s("timestamp").as_bytes(), s("token").as_bytes()],
    ));
    same(&s("signature"), &due)
}

/// Vonage: `&name=value` of every field but `sig`, sorted, with `&` and `=` in values as `_`.
fn vonage(secret: &str, p: &Post) -> bool {
    let mut all: Vec<&(String, String)> = p.fields.iter().filter(|(k, _)| k != "sig").collect();
    all.sort();
    let text: String = all
        .iter()
        .map(|(k, v)| format!("&{k}={}", v.replace(['&', '='], "_")))
        .collect();
    let due = hex::encode(hmac256(secret.as_bytes(), &[text.as_bytes()]));
    same(&p.field("sig").to_lowercase(), &due)
}

/// `sha256=<hex>` of the body.
fn hub(secret: &str, given: &str, body: &[u8]) -> bool {
    let due = hex::encode(hmac256(secret.as_bytes(), &[body]));
    same(given.strip_prefix("sha256=").unwrap_or(given), &due)
}

/// A gateway signs a post when it makes it; older ones are somebody's copy. Razorpay repeats a post for a day with the
/// same signature, Stripe signs each try anew.
const RAZORPAY_OLD: i64 = 26 * 3600;
const STRIPE_OLD: i64 = 300;

fn fresh(at: i64, old: i64) -> bool {
    let age = crate::gateway::now() / 1000 - at;
    (-300..=old).contains(&age)
}

fn razorpay(secret: &str, p: &Post) -> bool {
    let v: serde_json::Value = serde_json::from_slice(p.body).unwrap_or_default();
    hub(secret, p.header("x-razorpay-signature"), p.body)
        && fresh(crate::gateway::int(&v["created_at"]), RAZORPAY_OLD)
}

/// Stripe: `t=<time>,v1=<hex>` over `<time>.<body>`; several signatures while a secret is changed.
fn stripe(secret: &str, p: &Post) -> bool {
    let parts: Vec<(&str, &str)> = p
        .header("stripe-signature")
        .split(',')
        .filter_map(|x| x.trim().split_once('='))
        .collect();
    let time = parts.iter().find(|(k, _)| *k == "t").map_or("", |(_, v)| v);
    let due = hex::encode(hmac256(secret.as_bytes(), &[time.as_bytes(), b".", p.body]));
    time.parse().is_ok_and(|t| fresh(t, STRIPE_OLD))
        && parts.iter().any(|(k, v)| *k == "v1" && same(v, &due))
}

/// News about money counts only when it is proven: without a key in the connection it is refused.
fn must(key: &str, check: impl FnOnce(&str) -> bool) -> Signature {
    Signature::of(!key.is_empty() && check(key))
}

/// With a key in the connection the signature must be right; without one nothing can be said.
fn when(key: &str, check: impl FnOnce(&str) -> bool) -> Signature {
    if key.is_empty() {
        Signature::Unchecked
    } else {
        Signature::of(check(key))
    }
}

pub fn check(conn: &Conn, p: &Post) -> Signature {
    match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => when(&conn.secret("app_secret"), |k| {
            hub(k, p.header("x-hub-signature-256"), p.body)
        }),
        // What people write to a Page is answered, so it has to be proven.
        "facebook" | "instagram" => must(&conn.secret("client_secret"), |k| {
            hub(k, p.header("x-hub-signature-256"), p.body)
        }),
        "interakt" => when(&conn.secret("webhook_secret"), |k| {
            hub(k, p.header("interakt-signature"), p.body)
        }),
        "aisensy" => when(&conn.secret("webhook_secret"), |k| {
            hub(k, p.header("x-aisensy-signature"), p.body)
        }),
        "twilio-sms" | "twilio-voice" => when(&conn.secret("auth_token"), |k| {
            let due = STANDARD.encode(hmac1(
                k.as_bytes(),
                format!("{}{}", p.url, sorted(p.fields)).as_bytes(),
            ));
            same(p.header("x-twilio-signature"), &due)
        }),
        // Plivo signs messages this way and calls in another, so only a signature that is there can be wrong.
        "plivo-sms" | "plivo-voice" => match p.header("x-plivo-signature-v2") {
            "" => Signature::Unchecked,
            given => when(&conn.secret("auth_token"), |k| {
                let nonce = p.header("x-plivo-signature-v2-nonce");
                let due =
                    STANDARD.encode(hmac256(k.as_bytes(), &[p.url.as_bytes(), nonce.as_bytes()]));
                given.split(',').any(|g| same(g.trim(), &due))
            }),
        },
        "vonage" => when(&conn.secret("signature_secret"), |k| vonage(k, p)),
        "sendgrid" => when(&conn.cfg("webhook_key"), |k| sendgrid(k, p)),
        "resend" => when(&conn.secret("webhook_secret"), |k| resend(k, p)),
        "mailgun" => when(&conn.secret("webhook_signing_key"), |k| mailgun(k, p.body)),
        "postal" => when(&conn.cfg("webhook_key"), |k| postal(k, p)),
        "razorpay" | "razorpayx" => must(&conn.secret("webhook_secret"), |k| razorpay(k, p)),
        "stripe" => must(&conn.secret("webhook_secret"), |k| stripe(k, p)),
        _ => Signature::Unchecked,
    }
}

/// Can this provider sign, and does the connection hold what checks it? `None` when the provider cannot.
pub fn configured(conn: &Conn) -> Option<bool> {
    let (field, secret) = match conn.provider.id.as_str() {
        "meta-whatsapp" | "wapi" => ("app_secret", true),
        "interakt" | "aisensy" | "resend" | "razorpay" | "razorpayx" | "stripe" => {
            ("webhook_secret", true)
        }
        "twilio-sms" | "twilio-voice" | "plivo-sms" => ("auth_token", true),
        "vonage" => ("signature_secret", true),
        "facebook" | "instagram" => ("client_secret", true),
        "mailgun" => ("webhook_signing_key", true),
        "sendgrid" | "postal" => ("webhook_key", false),
        _ => return None,
    };
    let value = if secret {
        conn.secret(field)
    } else {
        conn.cfg(field)
    };
    Some(!value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_tests::conn;
    use serde_json::json;

    fn headers(list: &[(&'static str, &str)]) -> HeaderMap {
        list.iter()
            .map(|(k, v)| {
                (
                    axum::http::HeaderName::from_static(k),
                    v.parse().expect("header"),
                )
            })
            .collect()
    }

    fn fields(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn sha1_matches_the_standards() {
        assert_eq!(
            hex::encode(sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex::encode(sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        // RFC 2202, cases 2 and 6 (a key longer than a block).
        assert_eq!(
            hex::encode(hmac1(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        assert_eq!(
            hex::encode(hmac1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
    }

    #[test]
    fn twilio_signs_the_address_and_the_sorted_form() {
        // The example of Twilio's documentation.
        let f = fields(&[
            ("Digits", "1234"),
            ("To", "+18005551212"),
            ("From", "+14158675309"),
            ("Caller", "+14158675309"),
            ("CallSid", "CA1234567890ABCDE"),
        ]);
        let h = headers(&[("x-twilio-signature", "RSOYDt4T1cUTdK1PDd93/VVr8B8=")]);
        let post = |url: &'static str| Post {
            url,
            headers: &h,
            body: b"",
            fields: &f,
        };
        let c = conn("twilio-sms", json!({}), json!({ "auth_token": "12345" }));
        assert_eq!(
            check(&c, &post("https://mycompany.com/myapp.php?foo=1&bar=2")),
            Signature::Ok
        );
        assert_eq!(check(&c, &post("https://other.example/")), Signature::Bad);
    }

    #[test]
    fn checks_the_hmac_providers() {
        let body = br#"{"a":1}"#;
        let due = hex::encode(hmac256(b"s3", &[body]));
        for (provider, header, key) in [
            ("meta-whatsapp", "x-hub-signature-256", "app_secret"),
            ("interakt", "interakt-signature", "webhook_secret"),
            ("aisensy", "x-aisensy-signature", "webhook_secret"),
        ] {
            let good = headers(&[(header, &format!("sha256={due}"))]);
            let none = HeaderMap::new();
            let post = |headers| Post {
                url: "",
                headers,
                body,
                fields: &[],
            };
            let c = conn(provider, json!({}), json!({ key: "s3" }));
            assert_eq!(check(&c, &post(&good)), Signature::Ok, "{provider}");
            assert_eq!(check(&c, &post(&none)), Signature::Bad, "{provider}");
            let bare = conn(provider, json!({}), json!({}));
            assert_eq!(check(&bare, &post(&good)), Signature::Unchecked);
            assert_eq!(
                (configured(&c), configured(&bare)),
                (Some(true), Some(false))
            );
        }
        assert_eq!(configured(&conn("wati", json!({}), json!({}))), None);
    }

    #[test]
    fn checks_plivo_vonage_resend_and_mailgun() {
        let url = "https://x.example/api/inbound/c/t";
        let c = conn("plivo-sms", json!({}), json!({ "auth_token": "tok" }));
        let due = STANDARD.encode(hmac256(b"tok", &[url.as_bytes(), b"n1"]));
        let h = headers(&[
            ("x-plivo-signature-v2", &due),
            ("x-plivo-signature-v2-nonce", "n1"),
        ]);
        let post = |url, headers| Post {
            url,
            headers,
            body: b"",
            fields: &[],
        };
        assert_eq!(check(&c, &post(url, &h)), Signature::Ok);
        assert_eq!(check(&c, &post("https://y.example", &h)), Signature::Bad);
        let none = HeaderMap::new();
        assert_eq!(check(&c, &post(url, &none)), Signature::Unchecked);

        let sig = hex::encode(hmac256(b"vs", &[b"&messageId=m1&status=a_b"]));
        let f = fields(&[("status", "a&b"), ("messageId", "m1"), ("sig", &sig)]);
        let v = conn("vonage", json!({}), json!({ "signature_secret": "vs" }));
        let p = |fields| Post {
            url,
            headers: &none,
            body: b"",
            fields,
        };
        assert_eq!(check(&v, &p(&f)), Signature::Ok);
        assert_eq!(check(&v, &p(&f[..2])), Signature::Bad);

        // The example of Svix's documentation.
        let body = br#"{"test": 2432232314}"#;
        let h = headers(&[
            ("svix-id", "msg_p5jXN8AQM9LWM0D4loKWxJek"),
            ("svix-timestamp", "1614265330"),
            (
                "svix-signature",
                "v1,wrong v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=",
            ),
        ]);
        let post = |body| Post {
            url,
            headers: &h,
            body,
            fields: &[],
        };
        let r = conn(
            "resend",
            json!({}),
            json!({ "webhook_secret": "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw" }),
        );
        assert_eq!(check(&r, &post(body)), Signature::Ok);
        assert_eq!(check(&r, &post(b"{}")), Signature::Bad);

        let m = conn("mailgun", json!({}), json!({ "webhook_signing_key": "mk" }));
        let sig = hex::encode(hmac256(b"mk", &[b"17", b"tt"]));
        let body = json!({ "signature": { "timestamp": "17", "token": "tt", "signature": sig } })
            .to_string();
        assert_eq!(check(&m, &post(body.as_bytes())), Signature::Ok);
        assert_eq!(check(&m, &post(b"{}")), Signature::Bad);
    }

    /// The public ES256 example key pair of jwt.io.
    const EC_PRIVATE: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgevZzL1gdAFr88hb2
OF/2NxApJCzGCEDdfSp6VQO30hyhRANCAAQRWz+jn65BtOMvdyHKcvjBeBSDZH2r
1RTwjmYSi9R/zpBnuQ4EiMnCqfMPWiZqB4QdbAd0E7oH50VpuZ1P087G
-----END PRIVATE KEY-----";
    const EC_PUBLIC: &str = "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEEVs/o5+uQbTjL3chynL4wXgUg2R9\nq9UU8I5mEovUf86QZ7kOBIjJwqnzD1omageEHWwHdBO6B+dFabmdT9POxg==";

    /// The ASN.1 form of a raw signature.
    fn der(raw: &[u8]) -> Vec<u8> {
        let int = |n: &[u8]| {
            let mut n = n[n.iter().position(|b| *b != 0).unwrap_or(31)..].to_vec();
            if n[0] & 0x80 != 0 {
                n.insert(0, 0);
            }
            [&[0x02, u8::try_from(n.len()).unwrap()][..], &n].concat()
        };
        let both = [int(&raw[..32]), int(&raw[32..])].concat();
        [&[0x30, u8::try_from(both.len()).unwrap()][..], &both].concat()
    }

    #[test]
    fn checks_sendgrids_and_postals_public_keys() {
        let body = br#"[{"event":"open"}]"#;
        let key = jsonwebtoken::EncodingKey::from_ec_pem(EC_PRIVATE.as_bytes()).unwrap();
        let signed = crypto::sign(&[b"1700".as_slice(), body].concat(), &key, Algorithm::ES256);
        let raw = URL_SAFE_NO_PAD.decode(signed.unwrap()).unwrap();
        let h = headers(&[
            (
                "x-twilio-email-event-webhook-signature",
                &STANDARD.encode(der(&raw)),
            ),
            ("x-twilio-email-event-webhook-timestamp", "1700"),
        ]);
        let post = |body, headers| Post {
            url: "",
            headers,
            body,
            fields: &[],
        };
        let c = conn("sendgrid", json!({ "webhook_key": EC_PUBLIC }), json!({}));
        assert_eq!(check(&c, &post(body, &h)), Signature::Ok);
        assert_eq!(check(&c, &post(b"[]", &h)), Signature::Bad);
        let none = HeaderMap::new();
        assert_eq!(check(&c, &post(body, &none)), Signature::Bad);
        let broken = conn("sendgrid", json!({ "webhook_key": "nope" }), json!({}));
        assert_eq!(check(&broken, &post(body, &h)), Signature::Bad);
        let p = conn("postal", json!({ "webhook_key": "nope" }), json!({}));
        let h = headers(&[("x-postal-signature-256", "AAAA")]);
        assert_eq!(check(&p, &post(body, &h)), Signature::Bad);
        assert_eq!(check(&p, &post(body, &none)), Signature::Bad);
        assert!(ecdsa_raw(&[0x30, 2, 0x02, 9]).is_none());
        assert!(ecdsa_raw(&[0x31, 0]).is_none());
    }
}
