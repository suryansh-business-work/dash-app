//! More services the portals ask through lookups (`portal_engine::lookups`): signing a visitor in with Google, Apple or
//! Facebook, the text of a recording, stock photos, videos and music, and the check of a business's tax number.
//!
//! A question has a kind and a text. Answers have one shape per kind, whoever the provider is:
//! - `sign-in-google`, `sign-in-apple`, `sign-in-facebook`: the text is JSON `{ code, redirectUri, verifier }`; the
//!   answer `{ provider, id, email, emailVerified, name, nonce }`. Tokens stay here.
//! - `transcript`: the https address of a recording; `{ text, language, seconds }`.
//! - `stock-photos`, `stock-videos`, `stock-music`: words to look for; `{ items: [{ title, link, url, thumb, width,
//!   height, seconds, author, authorLink, license, source }] }`.
//! - `kyc-pan`, `kyc-gstin`: the number; `{ valid, name, tradeName, state, reason }`.

use crate::http::{Ctx, Req, truncate};
use crate::lookups::{Fault, read};
use crate::oauth::value_str;
use crate::store::Conn;
use crate::{storage, stores};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use std::time::Duration;

/// Every kind with the slot that answers it and its name in the log.
pub const KINDS: [(&str, &str, &str); 9] = [
    ("sign-in-google", "login-google", "Sign-in with Google"),
    ("sign-in-apple", "login-apple", "Sign-in with Apple"),
    (
        "sign-in-facebook",
        "login-facebook",
        "Sign-in with Facebook",
    ),
    ("transcript", "speech", "Recording to text"),
    ("stock-photos", "stock-media", "Stock photos"),
    ("stock-videos", "stock-media", "Stock videos"),
    ("stock-music", "stock-music", "Stock music"),
    ("kyc-pan", "kyc", "PAN check"),
    ("kyc-gstin", "kyc", "GSTIN check"),
];
/// Asked for the sign-in buttons to show: `{ items: [{ provider, clientId }] }`.
pub const SIGN_IN_OPTIONS: &str = "sign-in-options";
/// A long recording is read for minutes.
const LISTEN: Duration = Duration::from_secs(300);

#[cfg(test)]
pub fn supported(id: &str) -> bool {
    id == "sarvam" || KINDS.iter().any(|(kind, _, _)| answers(id, kind))
}

/// Does a provider answer a kind? One of a slot may know less than another.
pub fn answers(provider: &str, kind: &str) -> bool {
    match provider {
        "google-login" => kind == "sign-in-google",
        "apple-login" => kind == "sign-in-apple",
        "facebook-login" => kind == "sign-in-facebook",
        "deepgram" | "elevenlabs" => kind == "transcript",
        "pexels" | "pixabay" => matches!(kind, "stock-photos" | "stock-videos"),
        "unsplash" => kind == "stock-photos",
        "jamendo" => kind == "stock-music",
        "surepass" | "cashfree" => matches!(kind, "kyc-pan" | "kyc-gstin"),
        // It speaks, and writes down short clips only: `media.rs`.
        "sarvam" => false,
        _ => true,
    }
}

fn no(message: impl Into<String>) -> Fault {
    Fault {
        http: None,
        message: message.into(),
    }
}

pub async fn run(
    ctx: &Ctx,
    conn: &Conn,
    kind: &str,
    query: &str,
    limit: usize,
) -> Result<Value, Fault> {
    if !answers(&conn.provider.id, kind) {
        return Err(no(format!("{} does not answer this.", conn.provider.name)));
    }
    match kind {
        "sign-in-google" | "sign-in-apple" | "sign-in-facebook" => sign_in(ctx, conn, query).await,
        "transcript" => listen(ctx, conn, query).await,
        "kyc-pan" | "kyc-gstin" => tax_number(ctx, conn, kind, query).await,
        _ => stock(ctx, conn, kind, query, limit).await,
    }
}

/* ---------------------------------- sign-in --------------------------------- */

/// Apple's client secret: a short-lived token signed with the team's key.
fn apple_secret(conn: &Conn) -> Result<String, String> {
    let now = stores::unix_now();
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some(conn.cfg("key_id"));
    let claims = json!({ "iss": conn.cfg("team_id"), "iat": now, "exp": now + 600, "aud": "https://appleid.apple.com", "sub": conn.cfg("client_id") });
    let key = EncodingKey::from_ec_pem(stores::pem(&conn.secret("private_key")).as_bytes())
        .map_err(|_| "The private key is not the .p8 file's contents.".to_owned())?;
    encode(&header, &claims, &key).map_err(|e| format!("Could not sign the token: {e}"))
}

struct Came {
    code: String,
    redirect: String,
    verifier: String,
}

/// Trades a code for the visitor's tokens. They are read here and go nowhere.
async fn trade(ctx: &Ctx, conn: &Conn, came: &Came) -> Result<Value, Fault> {
    let (url, secret) = match conn.provider.id.as_str() {
        "google-login" => (
            "https://oauth2.googleapis.com/token",
            conn.secret("client_secret"),
        ),
        "apple-login" => ("https://appleid.apple.com/auth/token", apple_secret(conn)?),
        _ => (
            "https://graph.facebook.com/v27.0/oauth/access_token",
            conn.secret("client_secret"),
        ),
    };
    let mut form = vec![
        ("grant_type", "authorization_code".to_owned()),
        ("client_id", conn.cfg("client_id")),
        ("client_secret", secret),
        ("code", came.code.clone()),
        ("redirect_uri", came.redirect.clone()),
    ];
    if !came.verifier.is_empty() {
        form.push(("code_verifier", came.verifier.clone()));
    }
    read(&conn.provider.name, ctx.http.post(ctx.url(url)).form(&form)).await
}

/// What an id token says. It came straight from the provider over TLS, so its signature needs no check; whom it was
/// made for does.
fn claims(token: &str, client: &str) -> Option<Value> {
    let body = token.split('.').nth(1)?;
    let v: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(body).ok()?).ok()?;
    (v["aud"] == client && v["sub"].is_string()).then_some(v)
}

async fn sign_in(ctx: &Ctx, conn: &Conn, query: &str) -> Result<Value, Fault> {
    let v: Value = serde_json::from_str(query).unwrap_or_default();
    let came = Came {
        code: value_str(&v["code"]),
        redirect: value_str(&v["redirectUri"]),
        verifier: value_str(&v["verifier"]),
    };
    if came.code.is_empty() || came.redirect.is_empty() {
        return Err(no("A sign-in needs the code and its redirect address."));
    }
    let got = trade(ctx, conn, &came).await?;
    if conn.provider.id == "facebook-login" {
        let token = value_str(&got["access_token"]);
        let me = ctx
            .http
            .get(ctx.url("https://graph.facebook.com/v27.0/me?fields=id,name,email"))
            .bearer_auth(token);
        let me = read(&conn.provider.name, me).await?;
        // Facebook shares only addresses it has confirmed.
        return Ok(
            json!({ "provider": "facebook", "id": me["id"], "email": me["email"], "emailVerified": me["email"].is_string(), "name": me["name"], "nonce": null }),
        );
    }
    let c = claims(&value_str(&got["id_token"]), &conn.cfg("client_id"))
        .ok_or_else(|| no(format!("{} did not say who it is.", conn.provider.name)))?;
    let who = if conn.provider.id == "apple-login" {
        "apple"
    } else {
        "google"
    };
    // Apple says "true" as a word.
    let sure = value_str(&c["email_verified"]) == "true";
    Ok(
        json!({ "provider": who, "id": c["sub"], "email": c["email"], "emailVerified": sure, "name": c["name"], "nonce": c["nonce"] }),
    )
}

/// The keys are right when the provider refuses a code that cannot exist for being the code it is.
async fn test_sign_in(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    if conn.provider.id == "facebook-login" {
        let ask = ctx
            .http
            .post(ctx.url("https://graph.facebook.com/v27.0/oauth/access_token"));
        let form = [
            ("grant_type", "client_credentials".to_owned()),
            ("client_id", conn.cfg("client_id")),
            ("client_secret", conn.secret("client_secret")),
        ];
        read(&conn.provider.name, ask.form(&form))
            .await
            .map_err(|e| e.message)?;
        return Ok("The app ID and secret belong together.".into());
    }
    let came = Came {
        code: "dashapp-connection-test".into(),
        redirect: "https://example.com".into(),
        verifier: String::new(),
    };
    match trade(ctx, conn, &came).await {
        Ok(_) => Ok("The keys work.".into()),
        Err(e)
            if ["invalid_grant", "redirect_uri_mismatch"]
                .iter()
                .any(|w| e.message.contains(w)) =>
        {
            Ok("The keys work. Add the address visitors come back to at the provider.".into())
        }
        Err(e) if e.message.contains("invalid_client") => Err(format!(
            "{} does not know these keys: check each of them.",
            conn.provider.name
        )),
        Err(e) => Err(e.message),
    }
}

/* ---------------------------------- speech ---------------------------------- */

fn recording(query: &str) -> Result<&str, Fault> {
    match url::Url::parse(query) {
        Ok(u) if u.scheme() == "https" && u.username().is_empty() => Ok(query),
        _ => Err(no("Give the https address of the recording.")),
    }
}

async fn listen(ctx: &Ctx, conn: &Conn, query: &str) -> Result<Value, Fault> {
    let link = recording(query)?;
    let name = &conn.provider.name;
    let language = conn.cfg("language");
    if conn.provider.id == "deepgram" {
        let mut ask = vec![
            ("model", conn.cfg("model")),
            ("smart_format", "true".to_owned()),
        ];
        ask.push(if language.is_empty() {
            ("detect_language", "true".to_owned())
        } else {
            ("language", language.clone())
        });
        let req = deepgram(ctx, conn, "v1/listen", true)
            .query(&ask)
            .json(&json!({ "url": link }))
            .timeout(LISTEN);
        let v = read(name, req).await?;
        let heard = &v["results"]["channels"][0];
        let said = heard["detected_language"].as_str();
        return Ok(json!({ "text": heard["alternatives"][0]["transcript"],
            "language": said.map_or(language, str::to_owned), "seconds": v["metadata"]["duration"] }));
    }
    let model = conn.cfg("model");
    let mut fields = vec![("model_id", model.as_str()), ("cloud_storage_url", link)];
    if !language.is_empty() {
        fields.push(("language_code", &language));
    }
    let (kind, body) = storage::form_data(&fields);
    let req = ctx
        .http
        .post(ctx.url("https://api.elevenlabs.io/v1/speech-to-text"))
        .header("xi-api-key", conn.secret("api_key"))
        .header("content-type", kind)
        .body(body)
        .timeout(LISTEN);
    let v = read(name, req).await?;
    let end = v["words"]
        .as_array()
        .and_then(|w| w.last())
        .map_or(Value::Null, |w| w["end"].clone());
    Ok(json!({ "text": v["text"], "language": v["language_code"], "seconds": end }))
}

fn deepgram(ctx: &Ctx, conn: &Conn, path: &str, ask: bool) -> Req {
    let url = ctx.url(&format!("https://api.deepgram.com/{path}"));
    let req = if ask {
        ctx.http.post(url)
    } else {
        ctx.http.get(url)
    };
    req.header("Authorization", format!("Token {}", conn.secret("api_key")))
}

/* ---------------------------------- stock ----------------------------------- */

/// One picture, video or song: `more` is what only some of them have.
fn item(p: &Value, title: [&str; 2], link: &str, url: Value, thumb: Value, more: Value) -> Value {
    let words = title.iter().map(|k| value_str(&p[*k]));
    let mut v = json!({ "title": words.into_iter().find(|w| !w.is_empty()).unwrap_or_default(), "link": p[link], "url": url,
        "thumb": thumb, "width": p["width"], "height": p["height"], "seconds": p["duration"] });
    for (k, x) in more.as_object().into_iter().flatten() {
        v[k] = x.clone();
    }
    v
}

/// The best file of a Pexels video that is not larger than Full HD.
fn pexels_file(p: &Value) -> Value {
    let files = p["video_files"].as_array().cloned().unwrap_or_default();
    let width = |f: &Value| f["width"].as_u64().unwrap_or(0);
    let fits = files.iter().filter(|f| width(f) <= 1920);
    fits.max_by_key(|f| width(f))
        .or(files.first())
        .map_or(Value::Null, |f| f["link"].clone())
}

async fn stock(
    ctx: &Ctx,
    conn: &Conn,
    kind: &str,
    query: &str,
    limit: usize,
) -> Result<Value, Fault> {
    let key = conn.secret("api_key");
    let name = conn.provider.name.as_str();
    let (n, videos) = (limit.to_string(), kind == "stock-videos");
    let q = truncate(query, 100);
    let get = |url: &str| ctx.http.get(ctx.url(url));
    let (list, shape): (Value, fn(&Value) -> Value) = match conn.provider.id.as_str() {
        "pexels" => {
            let url = if videos {
                "https://api.pexels.com/videos/search"
            } else {
                "https://api.pexels.com/v1/search"
            };
            let ask = get(url)
                .query(&[("query", q.as_str()), ("per_page", &n)])
                .header("Authorization", &key);
            let mut v = read(name, ask).await?;
            if videos {
                (v["videos"].take(), |p| {
                    item(
                        p,
                        ["title", "url"],
                        "url",
                        pexels_file(p),
                        p["image"].clone(),
                        json!({ "author": p["user"]["name"], "authorLink": p["user"]["url"] }),
                    )
                })
            } else {
                (v["photos"].take(), |p| {
                    item(
                        p,
                        ["alt", "url"],
                        "url",
                        p["src"]["large2x"].clone(),
                        p["src"]["medium"].clone(),
                        json!({ "author": p["photographer"], "authorLink": p["photographer_url"] }),
                    )
                })
            }
        }
        "unsplash" => {
            let ask = get("https://api.unsplash.com/search/photos")
                .query(&[("query", q.as_str()), ("per_page", &n)])
                .header("Authorization", format!("Client-ID {key}"));
            let mut v = read(name, ask).await?;
            (v["results"].take(), |p| {
                item(
                    p,
                    ["alt_description", "description"],
                    "",
                    p["urls"]["regular"].clone(),
                    p["urls"]["small"].clone(),
                    json!({ "link": p["links"]["html"], "author": p["user"]["name"], "authorLink": p["user"]["links"]["html"] }),
                )
            })
        }
        "pixabay" => {
            let url = if videos {
                "https://pixabay.com/api/videos/"
            } else {
                "https://pixabay.com/api/"
            };
            // It answers no fewer than three.
            let few = limit.max(3).to_string();
            let ask = get(url).query(&[
                ("key", key.as_str()),
                ("q", &q),
                ("per_page", &few),
                ("safesearch", "true"),
            ]);
            let mut v = read(name, ask).await?;
            (v["hits"].take(), |p| {
                let film = &p["videos"]["medium"];
                let (url, thumb, size) = if film.is_object() {
                    (
                        &film["url"],
                        &film["thumbnail"],
                        (&film["width"], &film["height"]),
                    )
                } else {
                    (
                        &p["largeImageURL"],
                        &p["webformatURL"],
                        (&p["imageWidth"], &p["imageHeight"]),
                    )
                };
                let by = format!(
                    "https://pixabay.com/users/{}-{}/",
                    value_str(&p["user"]),
                    value_str(&p["user_id"])
                );
                item(
                    p,
                    ["tags", "type"],
                    "pageURL",
                    url.clone(),
                    thumb.clone(),
                    json!({ "width": size.0, "height": size.1, "author": p["user"], "authorLink": by }),
                )
            })
        }
        _ => {
            let ask = get("https://api.jamendo.com/v3.0/tracks/").query(&[
                ("client_id", conn.cfg("client_id").as_str()),
                ("format", "json"),
                ("limit", &n),
                ("search", &q),
                ("audioformat", "mp32"),
            ]);
            let mut v = read(name, ask).await?;
            jamendo_said(&v)?;
            (v["results"].take(), |p| {
                item(
                    p,
                    ["name", "id"],
                    "shareurl",
                    p["audio"].clone(),
                    p["image"].clone(),
                    json!({ "author": p["artist_name"], "authorLink": null, "license": p["license_ccurl"] }),
                )
            })
        }
    };
    let mut items: Vec<Value> = list
        .as_array()
        .into_iter()
        .flatten()
        .take(limit)
        .map(shape)
        .collect();
    for i in &mut items {
        i["source"] = json!(name);
    }
    Ok(json!({ "items": items }))
}

/// Jamendo refuses in a 200.
fn jamendo_said(v: &Value) -> Result<(), Fault> {
    if v["headers"]["status"] == "success" {
        return Ok(());
    }
    Err(Fault {
        http: (v["headers"]["code"] == 5).then_some(401),
        message: format!(
            "Jamendo answered: {}",
            truncate(&value_str(&v["headers"]["error_message"]), 200)
        ),
    })
}

/* ----------------------------------- KYC ------------------------------------ */

/// Is it written like a number of its kind? Nothing is paid for a typing mistake.
fn written(kind: &str, number: &str) -> bool {
    let b = number.as_bytes();
    let pan = |b: &[u8]| {
        b.len() == 10
            && b[..5].iter().all(u8::is_ascii_uppercase)
            && b[5..9].iter().all(u8::is_ascii_digit)
            && b[9].is_ascii_uppercase()
    };
    if kind == "kyc-pan" {
        pan(b)
    } else {
        b.len() == 15
            && b[..2].iter().all(u8::is_ascii_digit)
            && pan(&b[2..12])
            && b[12..]
                .iter()
                .all(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
    }
}

fn kyc(ctx: &Ctx, conn: &Conn, kind: &str, number: &str) -> Req {
    let live = conn.cfg("mode") != "test";
    let pan = kind == "kyc-pan";
    if conn.provider.id == "surepass" {
        let host = if live {
            "https://kyc-api.surepass.io"
        } else {
            "https://sandbox.surepass.io"
        };
        let path = if pan { "pan/pan" } else { "corporate/gstin" };
        return ctx
            .http
            .post(ctx.url(&format!("{host}/api/v1/{path}")))
            .bearer_auth(conn.secret("api_token"))
            .json(&json!({ "id_number": number }));
    }
    let host = if live {
        "https://api.cashfree.com"
    } else {
        "https://sandbox.cashfree.com"
    };
    let (path, body) = if pan {
        ("pan", json!({ "pan": number }))
    } else {
        ("gstin", json!({ "GSTIN": number }))
    };
    ctx.http
        .post(ctx.url(&format!("{host}/verification/{path}")))
        .header("x-client-id", conn.cfg("client_id"))
        .header("x-client-secret", conn.secret("client_secret"))
        .json(&body)
}

async fn tax_number(ctx: &Ctx, conn: &Conn, kind: &str, query: &str) -> Result<Value, Fault> {
    let number = query.replace([' ', '-'], "").to_ascii_uppercase();
    if !written(kind, &number) {
        return Err(no(if kind == "kyc-pan" {
            "A PAN has five letters, four digits and a letter."
        } else {
            "A GSTIN has 15 letters and digits."
        }));
    }
    // A provider may repeat the number in what it says: that goes neither into the log nor back.
    let quiet = |s: &str| truncate(&s.replace(&number, "the number"), 200);
    let v = match read(&conn.provider.name, kyc(ctx, conn, kind, &number)).await {
        Ok(v) => v,
        // "No such number" is an answer.
        Err(f) if matches!(f.http, Some(404 | 422)) => {
            return Ok(
                json!({ "valid": false, "name": null, "tradeName": null, "state": null, "reason": quiet(&f.message) }),
            );
        }
        Err(mut f) => {
            f.message = quiet(&f.message);
            return Err(f);
        }
    };
    let surepass = conn.provider.id == "surepass";
    let (valid, d) = if surepass {
        (v["success"] == true, &v["data"])
    } else {
        (v["valid"] == true, &v)
    };
    let first = |keys: [&str; 2]| {
        let all = keys.iter().map(|k| value_str(&d[*k]));
        all.into_iter().find(|w| valid && !w.is_empty())
    };
    let (name, trade, state) = if surepass {
        (
            first(["full_name", "legal_name"]),
            first(["business_name", "trade_name"]),
            first(["gstin_status", "pan_status"]),
        )
    } else {
        (
            first(["registered_name", "legal_name_of_business"]),
            first(["trade_name_of_business", "trade_name"]),
            first(["gst_in_status", "pan_status"]),
        )
    };
    let reason = (!valid).then(|| quiet(&value_str(&v["message"])));
    Ok(
        json!({ "valid": valid, "name": name, "tradeName": trade, "state": state, "reason": reason }),
    )
}

/* ----------------------------------- test ----------------------------------- */

/// Proof that the keys work, asked as cheaply as each provider allows.
pub async fn test(ctx: &Ctx, conn: &Conn) -> Result<String, String> {
    let name = conn.provider.name.as_str();
    match conn.provider.id.as_str() {
        "google-login" | "apple-login" | "facebook-login" => return test_sign_in(ctx, conn).await,
        "deepgram" => {
            let v = read(name, deepgram(ctx, conn, "v1/projects", false)).await;
            let v = v.map_err(|e| e.message)?;
            return Ok(format!(
                "The key works in the project {}.",
                value_str(&v["projects"][0]["name"])
            ));
        }
        "elevenlabs" => {
            let ask = ctx.http.get(ctx.url("https://api.elevenlabs.io/v1/models"));
            let ask = ask.header("xi-api-key", conn.secret("api_key"));
            read(name, ask).await.map_err(|e| e.message)?;
        }
        "sarvam" => {
            // Nothing there is free to ask: one word is read aloud.
            let word = json!({ "text": "Namaste", "language": "hi" });
            crate::media::work(ctx, conn, "tts.speak", &word).await?;
        }
        "surepass" | "cashfree" => {
            // A number that cannot exist is refused for what it is only after the keys are accepted.
            return match read(name, kyc(ctx, conn, "kyc-pan", "TEST")).await {
                Err(f) if !matches!(f.http, Some(400 | 404 | 422)) => Err(if f.http == Some(403) {
                    format!("{} Is this server's address allowed there?", f.message)
                } else {
                    f.message
                }),
                _ => Ok("The keys work.".into()),
            };
        }
        "jamendo" => {
            stock(ctx, conn, "stock-music", "piano", 1)
                .await
                .map_err(|e| e.message)?;
        }
        _ => {
            stock(ctx, conn, "stock-photos", "office", 1)
                .await
                .map_err(|e| e.message)?;
        }
    }
    Ok("The key works.".into())
}
