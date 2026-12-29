//! File storage: Bunny Storage, ImageKit, Cloudinary and any S3-compatible bucket (AWS S3, Cloudflare R2,
//! DigitalOcean Spaces, Backblaze B2, Wasabi). A test lists one item; an upload returns the file's public URL. Google
//! Drive is one too: its files stay private, and the address is their page there.

use crate::http::{Ctx, json_or_error, truncate};
use crate::oauth::value_str;
use crate::store::Conn;
use hmac::{Hmac, KeyInit, Mac};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use sha2::{Digest, Sha256};

#[cfg(test)]
pub fn supported(id: &str) -> bool {
    matches!(
        id,
        "bunny-storage" | "imagekit" | "cloudinary" | "s3" | "google-drive"
    )
}

/// Where an uploaded file ended up.
#[derive(Debug, PartialEq)]
pub struct Uploaded {
    pub url: String,
    pub path: String,
}

/// RFC 3986 unreserved characters stay; everything else is percent-encoded (S3's `UriEncode`).
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub fn encode(s: &str) -> String {
    utf8_percent_encode(s, UNRESERVED).to_string()
}

/// A path with each segment encoded and the slashes kept.
fn encode_path(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

fn split_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some((folder, name)) => (folder, name),
        None => ("", path),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A `multipart/form-data` body: text fields, then the file. Returns the content type and the body.
pub fn multipart(
    fields: &[(&str, &str)],
    file_name: &str,
    mime: &str,
    bytes: &[u8],
) -> (String, Vec<u8>) {
    let boundary = boundary();
    let mut body = Vec::with_capacity(bytes.len() + 512);
    for (k, v) in fields {
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                .as_bytes(),
        );
    }
    let safe_name = file_name.replace(['"', '\r', '\n'], "_");
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// Text fields only, as a form with parts.
pub fn form_data(fields: &[(&str, &str)]) -> (String, Vec<u8>) {
    let boundary = boundary();
    let mut body = String::new();
    for (k, v) in fields {
        body +=
            &format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n");
    }
    body += &format!("--{boundary}--\r\n");
    let kind = format!("multipart/form-data; boundary={boundary}");
    (kind, body.into_bytes())
}

fn boundary() -> String {
    let word = crate::vault::token(18).replace(['-', '_'], "x");
    format!("dashapp{word}")
}

// ---- Google Drive ----

const DRIVE: &str = "https://www.googleapis.com/drive/v3/files";
const DRIVE_FOLDER: &str = "application/vnd.google-apps.folder";

async fn drive(req: crate::http::Req) -> Result<serde_json::Value, String> {
    let said = |e: String| format!("Google Drive: {e}");
    let res = req.send().await.map_err(|e| said(e.to_string()))?;
    json_or_error(res).await.map_err(said)
}

/// The folder of this name that the app made, or a new one. The permission covers only what the app made itself.
async fn drive_folder(ctx: &Ctx, token: &str, name: &str, under: &str) -> Result<String, String> {
    let quoted = name.replace('\\', "\\\\").replace('\'', "\\'");
    let q = format!(
        "name = '{quoted}' and mimeType = '{DRIVE_FOLDER}' and trashed = false and '{under}' in parents"
    );
    let ask = [
        ("q", q.as_str()),
        ("fields", "files(id)"),
        ("pageSize", "1"),
    ];
    let found = ctx.http.get(ctx.url(DRIVE)).query(&ask).bearer_auth(token);
    let id = value_str(&drive(found).await?["files"][0]["id"]);
    if !id.is_empty() {
        return Ok(id);
    }
    let about = serde_json::json!({ "name": name, "mimeType": DRIVE_FOLDER, "parents": [under] });
    let make = ctx.http.post(ctx.url(DRIVE)).bearer_auth(token);
    Ok(value_str(&drive(make.json(&about)).await?["id"]))
}

/// The folder at `folder` (parts with slashes between them) inside the connection's own folder `top`, made where it is
/// not there yet.
pub async fn drive_path(ctx: &Ctx, token: &str, top: &str, folder: &str) -> Result<String, String> {
    let mut under = "root".to_owned();
    for part in std::iter::once(top).chain(folder.split('/')) {
        if !part.trim().is_empty() {
            under = drive_folder(ctx, token, part.trim(), &under).await?;
        }
    }
    Ok(under)
}

async fn drive_upload(
    ctx: &Ctx,
    conn: &mut Conn,
    path: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<Uploaded, String> {
    let (token, _) = crate::oauth::access_token(ctx, conn).await?;
    let (folder, name) = split_path(path);
    let under = drive_path(ctx, &token, &conn.cfg("folder"), folder).await?;
    let boundary = boundary();
    let about = serde_json::json!({ "name": name, "parents": [under] });
    let mut body = format!(
        "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n--{boundary}\r\nContent-Type: {mime}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let url = "https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart&fields=id,webViewLink";
    let kind = format!("multipart/related; boundary={boundary}");
    let req = ctx.http.post(ctx.url(url)).bearer_auth(token);
    let v = drive(req.header("content-type", kind).body(body)).await?;
    Ok(Uploaded {
        url: value_str(&v["webViewLink"]),
        path: value_str(&v["id"]),
    })
}

// ---- Bunny ----

/// The storage API host of a zone's primary region. A wrong region answers 401, like a wrong password.
fn bunny_host(region: &str) -> String {
    match region {
        "" | "de" => "storage.bunnycdn.com".to_owned(),
        r => format!("{r}.storage.bunnycdn.com"),
    }
}

fn bunny_url(conn: &Conn, path: &str) -> String {
    format!(
        "https://{}/{}/{}",
        bunny_host(&conn.cfg("region")),
        encode(&conn.cfg("storage_zone")),
        encode_path(path)
    )
}

// ---- S3 (Signature Version 4) ----

type HmacSha256 = Hmac<Sha256>;

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut m = HmacSha256::new_from_slice(key).expect("HMAC takes any key length");
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

/// One request to sign: `headers` are lowercase names with their values, `host` among them.
pub struct SigV4<'a> {
    pub method: &'a str,
    /// The encoded path, starting with `/`.
    pub path: &'a str,
    /// Encoded `name=value` pairs.
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub payload_hash: &'a str,
    pub region: &'a str,
    pub service: &'a str,
    /// `YYYYMMDDTHHMMSSZ`
    pub amz_date: &'a str,
}

/// The `Authorization` header of AWS Signature Version 4.
pub fn sigv4_authorization(r: &SigV4, access_key: &str, secret_key: &str) -> String {
    let mut query = r.query.clone();
    query.sort();
    let canonical_query = query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let mut headers: Vec<(String, String)> = r
        .headers
        .iter()
        .map(|(k, v)| (k.to_lowercase(), v.trim().to_owned()))
        .collect();
    headers.sort();
    let canonical_headers: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed = headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical = format!(
        "{}\n{}\n{canonical_query}\n{canonical_headers}\n{signed}\n{}",
        r.method, r.path, r.payload_hash
    );
    let day = &r.amz_date[..8];
    let scope = format!("{day}/{}/{}/aws4_request", r.region, r.service);
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{scope}\n{}",
        r.amz_date,
        sha256_hex(canonical.as_bytes())
    );
    let k = hmac(format!("AWS4{secret_key}").as_bytes(), day);
    let k = hmac(&k, r.region);
    let k = hmac(&k, r.service);
    let k = hmac(&k, "aws4_request");
    let signature = hex::encode(hmac(&k, &to_sign));
    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed}, Signature={signature}"
    )
}

/// Now as `YYYYMMDDTHHMMSSZ`.
fn amz_now() -> String {
    let iso = mongodb::bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let digits: String = iso.chars().take(19).filter(char::is_ascii_digit).collect();
    format!("{}T{}Z", &digits[..8], &digits[8..14])
}

/// The bucket's endpoint: the one given (R2, Spaces, B2, Wasabi), else the AWS regional one. Requests go
/// path-style (`endpoint/bucket/key`), which every one of them takes and which works for bucket names with dots.
fn s3_endpoint(conn: &Conn) -> String {
    let e = conn.cfg("endpoint");
    if e.is_empty() {
        format!("https://s3.{}.amazonaws.com", conn.cfg("region"))
    } else {
        e.trim_end_matches('/').to_owned()
    }
}

async fn s3_request(
    ctx: &Ctx,
    conn: &Conn,
    method: reqwest::Method,
    key: &str,
    query: Vec<(String, String)>,
    body: Option<(Vec<u8>, String)>,
) -> Result<reqwest::Response, String> {
    let endpoint = s3_endpoint(conn);
    let host = url::Url::parse(&endpoint)
        .ok()
        .and_then(|u| {
            u.host_str().map(|h| {
                u.port()
                    .map_or_else(|| h.to_owned(), |p| format!("{h}:{p}"))
            })
        })
        .ok_or("The endpoint is not a URL.")?;
    let path = format!("/{}/{}", encode(&conn.cfg("bucket")), encode_path(key));
    let payload_hash = body
        .as_ref()
        .map_or_else(|| sha256_hex(b""), |(b, _)| sha256_hex(b));
    let amz_date = amz_now();
    let mut headers = vec![
        ("host".to_owned(), host),
        ("x-amz-content-sha256".to_owned(), payload_hash.clone()),
        ("x-amz-date".to_owned(), amz_date.clone()),
    ];
    if let Some((_, mime)) = &body {
        headers.push(("content-type".to_owned(), mime.clone()));
    }
    let auth = sigv4_authorization(
        &SigV4 {
            method: method.as_str(),
            path: &path,
            query: query.clone(),
            headers: headers.clone(),
            payload_hash: &payload_hash,
            region: &conn.cfg("region"),
            service: "s3",
            amz_date: &amz_date,
        },
        &conn.cfg("access_key_id"),
        &conn.secret("secret_access_key"),
    );
    let q = query
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let url = if q.is_empty() {
        format!("{endpoint}{path}")
    } else {
        format!("{endpoint}{path}?{q}")
    };
    let mut req = ctx
        .http
        .request(method, ctx.url(&url))
        .header("authorization", auth);
    for (k, v) in headers.into_iter().filter(|(k, _)| k != "host") {
        req = req.header(k, v);
    }
    if let Some((bytes, _)) = body {
        req = req.body(bytes);
    }
    req.send().await.map_err(|e| {
        // A made-up R2 account id fails before HTTP.
        format!("Could not reach the endpoint ({e}); check the endpoint and account id.")
    })
}

/// The text of the first `<tag>` in an XML answer.
fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    Some(xml[start..end].to_owned())
}

async fn s3_error(res: reqwest::Response) -> String {
    let status = res.status().as_u16();
    let text = res.text().await.unwrap_or_default();
    match (xml_tag(&text, "Code"), xml_tag(&text, "Message")) {
        (Some(code), Some(message)) => format!("{status} {code}: {message}"),
        (Some(code), None) => format!("{status} {code}"),
        _ => format!("{status} {}", truncate(&text, 200)),
    }
}

// ---- The adapter ----

pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    match conn.provider.id.as_str() {
        "bunny-storage" => {
            let items = json_or_error(
                ctx.http
                    .get(ctx.url(&format!("{}/", bunny_url(conn, "").trim_end_matches('/'))))
                    .header("AccessKey", conn.secret("password"))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| {
                format!("Bunny: {e} (a wrong region answers like a wrong password: check both)")
            })?;
            Ok(format!(
                "Reached the storage zone {} ({} items at the top).",
                conn.cfg("storage_zone"),
                items.as_array().map_or(0, Vec::len)
            ))
        }
        "imagekit" => {
            json_or_error(
                ctx.http
                    .get(ctx.url("https://api.imagekit.io/v1/files?limit=1"))
                    .basic_auth(conn.secret("private_key"), Some(""))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| format!("ImageKit: {e}"))?;
            Ok("The private key can read and upload media.".into())
        }
        "cloudinary" => {
            let v = json_or_error(
                ctx.http
                    .get(ctx.url(&format!(
                        "https://api.cloudinary.com/v1_1/{}/ping",
                        conn.cfg("cloud_name")
                    )))
                    .basic_auth(conn.cfg("api_key"), Some(conn.secret("api_secret")))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| format!("Cloudinary: {e} (check the cloud name and the secret)"))?;
            if v["status"] == "ok" {
                Ok(format!(
                    "Connected to the cloud {}.",
                    conn.cfg("cloud_name")
                ))
            } else {
                Err(format!("Cloudinary answered {}.", value_str(&v)))
            }
        }
        "s3" => {
            let res = s3_request(
                ctx,
                conn,
                reqwest::Method::GET,
                "",
                vec![
                    ("list-type".into(), "2".into()),
                    ("max-keys".into(), "1".into()),
                ],
                None,
            )
            .await?;
            if !res.status().is_success() {
                return Err(format!("S3: {}", s3_error(res).await));
            }
            Ok(format!("Can list the bucket {}.", conn.cfg("bucket")))
        }
        "google-drive" => {
            crate::adapters::identify(ctx, conn).await?;
            Ok(format!("Connected as {}.", conn.account("name")))
        }
        other => Err(format!("{other} is not a storage provider.")),
    }
}

pub async fn upload(
    ctx: &Ctx,
    conn: &mut Conn,
    path: &str,
    mime: &str,
    bytes: Vec<u8>,
) -> Result<Uploaded, String> {
    let path = path.trim_start_matches('/');
    let public = |base: String| {
        let base = base.trim_end_matches('/').to_owned();
        (!base.is_empty()).then(|| format!("{base}/{}", encode_path(path)))
    };
    match conn.provider.id.as_str() {
        "google-drive" => drive_upload(ctx, conn, path, mime, &bytes).await,
        "bunny-storage" => {
            let checksum = sha256_hex(&bytes).to_uppercase();
            let res = ctx
                .http
                .put(ctx.url(&bunny_url(conn, path)))
                .header("AccessKey", conn.secret("password"))
                .header("Checksum", checksum)
                .header("content-type", "application/octet-stream")
                .body(bytes)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !res.status().is_success() {
                let status = res.status().as_u16();
                let body = res.text().await.unwrap_or_default();
                return Err(format!("Bunny: {status} {}", truncate(&body, 200)));
            }
            Ok(Uploaded {
                url: public(conn.cfg("public_url")).unwrap_or_default(),
                path: path.to_owned(),
            })
        }
        "imagekit" => {
            let (folder, name) = split_path(path);
            let folder = format!("/{folder}");
            let (content_type, body) = multipart(
                &[
                    ("fileName", name),
                    ("folder", &folder),
                    ("useUniqueFileName", "true"),
                ],
                name,
                mime,
                &bytes,
            );
            let v = json_or_error(
                ctx.http
                    .post(ctx.url("https://upload.imagekit.io/api/v1/files/upload"))
                    .basic_auth(conn.secret("private_key"), Some(""))
                    .header("content-type", content_type)
                    .body(body)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| format!("ImageKit: {e}"))?;
            Ok(Uploaded {
                url: value_str(&v["url"]),
                path: value_str(&v["filePath"]),
            })
        }
        "cloudinary" => {
            let (folder, name) = split_path(path);
            let mut fields = vec![("use_filename", "true"), ("unique_filename", "true")];
            if !folder.is_empty() {
                fields.push(("folder", folder));
            }
            let (content_type, body) = multipart(&fields, name, mime, &bytes);
            let v = json_or_error(
                ctx.http
                    .post(ctx.url(&format!(
                        "https://api.cloudinary.com/v1_1/{}/auto/upload",
                        conn.cfg("cloud_name")
                    )))
                    // Server-side uploads may use the key and secret directly instead of a signature.
                    .basic_auth(conn.cfg("api_key"), Some(conn.secret("api_secret")))
                    .header("content-type", content_type)
                    .body(body)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?,
            )
            .await
            .map_err(|e| format!("Cloudinary: {e}"))?;
            Ok(Uploaded {
                url: value_str(&v["secure_url"]),
                path: value_str(&v["public_id"]),
            })
        }
        "s3" => {
            let res = s3_request(
                ctx,
                conn,
                reqwest::Method::PUT,
                path,
                vec![],
                Some((bytes, mime.to_owned())),
            )
            .await?;
            if !res.status().is_success() {
                return Err(format!("S3: {}", s3_error(res).await));
            }
            let url = public(conn.cfg("public_url")).unwrap_or_else(|| {
                format!(
                    "{}/{}/{}",
                    s3_endpoint(conn),
                    encode(&conn.cfg("bucket")),
                    encode_path(path)
                )
            });
            Ok(Uploaded {
                url,
                path: path.to_owned(),
            })
        }
        other => Err(format!("{other} is not a storage provider.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sigv4_matches_the_aws_example() {
        // "Example: GET Object" of the AWS Signature Version 4 documentation for S3.
        let auth = sigv4_authorization(
            &SigV4 {
                method: "GET",
                path: "/test.txt",
                query: vec![],
                headers: vec![
                    ("host".into(), "examplebucket.s3.amazonaws.com".into()),
                    ("range".into(), "bytes=0-9".into()),
                    (
                        "x-amz-content-sha256".into(),
                        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
                    ),
                    ("x-amz-date".into(), "20130524T000000Z".into()),
                ],
                payload_hash: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                region: "us-east-1",
                service: "s3",
                amz_date: "20130524T000000Z",
            },
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
        );
        assert_eq!(
            auth,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;range;x-amz-content-sha256;x-amz-date, Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn helpers() {
        assert_eq!(encode_path("my folder/a+b.png"), "my%20folder/a%2Bb.png");
        assert_eq!(split_path("a/b/c.png"), ("a/b", "c.png"));
        assert_eq!(split_path("c.png"), ("", "c.png"));
        assert_eq!(bunny_host("de"), "storage.bunnycdn.com");
        assert_eq!(bunny_host("ny"), "ny.storage.bunnycdn.com");
        assert_eq!(
            xml_tag("<Error><Code>AccessDenied</Code></Error>", "Code").as_deref(),
            Some("AccessDenied")
        );
        assert!(xml_tag("<a/>", "Code").is_none());
        let now = amz_now();
        assert_eq!(now.len(), 16);
        assert!(now.ends_with('Z') && now.as_bytes()[8] == b'T');
        let (ct, body) = multipart(&[("fileName", "x.png")], "x.png", "image/png", b"PNG");
        let text = String::from_utf8_lossy(&body);
        let boundary = ct.trim_start_matches("multipart/form-data; boundary=");
        assert!(text.contains("name=\"fileName\"\r\n\r\nx.png\r\n"));
        assert!(text.contains("filename=\"x.png\"\r\nContent-Type: image/png\r\n\r\nPNG\r\n"));
        assert!(text.ends_with(&format!("--{boundary}--\r\n")));
    }
}
