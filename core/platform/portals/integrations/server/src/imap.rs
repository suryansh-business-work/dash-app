//! Reading an inbox over IMAP (RFC 3501), as far as incoming email needs it: sign in, open the inbox without a right
//! to change it, ask what came since a day and fetch single mails without marking them read. TLS from the first byte
//! only (port 993); a server that offers nothing else never gets the password.

use crate::http::Ctx;
use crate::receipts::millis;
use crate::store::Conn;
use mongodb::bson::DateTime;
use serde_json::json;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufStream};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::aws_lc_rs;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};

const PORT: u16 = 993;
const REACH: Duration = Duration::from_secs(20);
/// One answer of the server; a mail of a megabyte over a slow line fits.
const PATIENCE: Duration = Duration::from_secs(60);
const LINE: u64 = 512 * 1024;
/// How much of a mail is read: the words come first, big attachments after them.
const MAIL: usize = 1024 * 1024;
/// Mails looked at in one go.
const MOST: usize = 2000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

trait Line: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Line for T {}

/// One answer: its text, and what came in it as a counted block.
#[derive(Default)]
struct Said {
    text: String,
    blocks: Vec<Vec<u8>>,
}

pub struct Inbox {
    line: BufStream<Box<dyn Line>>,
    /// The ids of mails count anew when this changes.
    validity: String,
    tag: u32,
}

fn tls() -> Arc<ClientConfig> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let config =
                ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
                    .with_safe_default_protocol_versions()
                    .expect("it speaks TLS 1.2 and 1.3")
                    .with_root_certificates(roots)
                    .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

async fn dial(ctx: &Ctx, host: &str, port: u16) -> Result<Box<dyn Line>, String> {
    let at = ctx.address(host, port).await?;
    let tcp = TcpStream::connect(at).await.map_err(|e| e.to_string())?;
    // The stand-in of the tests has no certificate.
    if cfg!(test) && ctx.base.is_some() {
        return Ok(Box::new(tcp));
    }
    let name = ServerName::try_from(host.to_owned()).map_err(|e| e.to_string())?;
    let safe = TlsConnector::from(tls()).connect(name, tcp).await;
    Ok(Box::new(safe.map_err(|e| e.to_string())?))
}

/// A word in quotes; one with a line break could not be told from the next command.
fn quoted(s: &str) -> Result<String, String> {
    if s.contains(['\r', '\n', '\0']) {
        return Err("The user name and password may not hold a line break.".into());
    }
    Ok(format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"")
    ))
}

/// The size of the counted block that follows this line: `… {1234}`.
fn block(line: &str) -> Option<usize> {
    let (_, n) = line.trim_end().strip_suffix('}')?.rsplit_once('{')?;
    n.parse().ok()
}

/// `24-Dec-2026`: searches take a day.
fn day(ms: i64) -> String {
    let at = DateTime::from_millis(ms)
        .try_to_rfc3339_string()
        .unwrap_or_default();
    let mut parts = at.get(..10).unwrap_or("1970-01-01").split('-');
    let year = parts.next().unwrap_or_default().to_owned();
    let month: usize = parts.next().and_then(|m| m.parse().ok()).unwrap_or(1);
    let month = MONTHS[month.clamp(1, 12) - 1];
    format!("{}-{month}-{year}", parts.next().unwrap_or("01"))
}

/// When the mail came to the mailbox: `INTERNALDATE "24-Dec-2026 10:20:30 +0530"`.
fn came(text: &str) -> Option<i64> {
    let at = text.split_once("INTERNALDATE \"")?.1.split_once('"')?.0;
    let mut words = at.split_whitespace();
    let (date, time, zone) = (words.next()?, words.next()?, words.next()?);
    let mut date = date.split('-');
    let (d, m, y) = (date.next()?, date.next()?, date.next()?);
    let month = MONTHS.iter().position(|x| m.eq_ignore_ascii_case(x))? + 1;
    let (hours, minutes) = zone.split_at_checked(3)?;
    millis(&json!(format!(
        "{y}-{month:02}-{d:0>2}T{time}{hours}:{minutes}"
    )))
}

/// The number of the mail an answer is about: `… UID 42 …`.
fn uid(text: &str) -> Option<u32> {
    let rest = text.split_once("UID ")?.1;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

impl Inbox {
    /// Signs in and opens the inbox, so that nothing in it can be changed.
    pub async fn open(ctx: &Ctx, conn: &Conn) -> Result<Self, String> {
        let host = conn.cfg("imap_host");
        if host.is_empty() {
            return Err("Write the IMAP host to read incoming email.".into());
        }
        let port = match conn.cfg("imap_port") {
            p if p.is_empty() => PORT,
            p => p.parse().map_err(|_| "The IMAP port must be a number.")?,
        };
        let (user, password) = (conn.cfg("username"), conn.secret("password"));
        if user.is_empty() || password.is_empty() {
            return Err("Reading incoming email needs the user name and password.".into());
        }
        let line = tokio::time::timeout(REACH, dial(ctx, &host, port))
            .await
            .unwrap_or_else(|_| Err("it did not answer".into()))
            .map_err(|e| format!("{host} could not be reached over IMAP with TLS: {e}"))?;
        let mut me = Self {
            line: BufStream::new(line),
            validity: String::new(),
            tag: 0,
        };
        me.said().await.map_err(|e| format!("{host}: {e}"))?;
        me.ask(&format!("LOGIN {} {}", quoted(&user)?, quoted(&password)?))
            .await
            .map_err(|e| format!("{host} refused the IMAP sign-in: {e}"))?;
        let opened = me.ask("EXAMINE INBOX").await?;
        me.validity = opened
            .iter()
            .find_map(|s| s.text.split_once("[UIDVALIDITY ")?.1.split_once(']'))
            .map(|(n, _)| n.to_owned())
            .unwrap_or_default();
        Ok(me)
    }

    async fn said(&mut self) -> Result<Said, String> {
        tokio::time::timeout(PATIENCE, self.next())
            .await
            .unwrap_or_else(|_| Err("the mail server stopped answering".into()))
    }

    /// One answer of the server, with its counted blocks.
    async fn next(&mut self) -> Result<Said, String> {
        let mut out = Said::default();
        loop {
            let mut line = Vec::new();
            let mut some = (&mut self.line).take(LINE);
            let read = some.read_until(b'\n', &mut line);
            read.await.map_err(|e| e.to_string())?;
            if !line.ends_with(b"\n") {
                return Err("the mail server broke off".into());
            }
            let line = String::from_utf8_lossy(&line);
            out.text.push_str(line.trim_end());
            let Some(n) = block(&line) else {
                return Ok(out);
            };
            if n > 2 * MAIL {
                return Err("the mail server sent more than was asked for".into());
            }
            let mut bytes = vec![0; n];
            let read = self.line.read_exact(&mut bytes);
            read.await.map_err(|e| e.to_string())?;
            out.blocks.push(bytes);
        }
    }

    /// Asks, and collects what comes until the server says that it is done.
    async fn ask(&mut self, what: &str) -> Result<Vec<Said>, String> {
        self.tag += 1;
        let tag = format!("a{} ", self.tag);
        let sent = async {
            let line = format!("{tag}{what}\r\n");
            self.line.write_all(line.as_bytes()).await?;
            self.line.flush().await
        };
        sent.await.map_err(|e| e.to_string())?;
        let mut all = Vec::new();
        loop {
            let said = self.said().await?;
            let Some(end) = said.text.strip_prefix(&tag) else {
                all.push(said);
                continue;
            };
            let (how, why) = end.split_once(' ').unwrap_or((end, end));
            if how.eq_ignore_ascii_case("OK") {
                return Ok(all);
            }
            return Err(why.to_owned());
        }
    }

    /// The ids of what came to the inbox since then, oldest first.
    pub async fn since(&mut self, since: i64) -> Result<Vec<String>, String> {
        // The server counts days in its own time zone.
        let query = format!("UID SEARCH SINCE {}", day(since - 86_400_000));
        let mut found: Vec<u32> = self
            .ask(&query)
            .await?
            .iter()
            .filter_map(|s| s.text.strip_prefix("* SEARCH"))
            .flat_map(|s| s.split_whitespace().filter_map(|n| n.parse().ok()))
            .collect();
        if found.is_empty() {
            return Ok(Vec::new());
        }
        found.sort_unstable();
        let newest = &found[found.len().saturating_sub(MOST)..];
        let set: Vec<String> = newest.iter().map(ToString::to_string).collect();
        let query = format!("UID FETCH {} (INTERNALDATE)", set.join(","));
        let mut dated: Vec<(i64, u32)> = self
            .ask(&query)
            .await?
            .iter()
            .filter_map(|s| Some((came(&s.text)?, uid(&s.text)?)))
            .filter(|(at, _)| *at >= since)
            .collect();
        dated.sort_unstable();
        let id = |(_, n): &(i64, u32)| format!("{}.{n}", self.validity);
        Ok(dated.iter().map(id).collect())
    }

    /// When a mail came, and its first megabyte; nothing when it is gone.
    pub async fn mail(&mut self, id: &str) -> Result<Option<(Option<i64>, Vec<u8>)>, String> {
        let n = id.rsplit('.').next().unwrap_or_default();
        let query = format!("UID FETCH {n} (INTERNALDATE BODY.PEEK[]<0.{MAIL}>)");
        let got = self.ask(&query).await?;
        Ok(got
            .into_iter()
            .find(|s| !s.blocks.is_empty())
            .map(|mut s| (came(&s.text), s.blocks.remove(0))))
    }

    pub async fn close(mut self) {
        let _ = self.ask("LOGOUT").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_blocks() {
        assert_eq!(quoted("a\"b\\c").unwrap(), "\"a\\\"b\\\\c\"");
        assert!(quoted("a\r\nb").is_err());
        assert_eq!(block("* 1 FETCH (BODY[] {42}\r\n"), Some(42));
        assert_eq!(block("* OK {not one}"), None);
        assert_eq!(uid("* 3 FETCH (UID 77 INTERNALDATE \"x\")"), Some(77));
        assert_eq!(uid("* 3 FETCH (INTERNALDATE \"x\" UID 78"), Some(78));
        assert_eq!(uid("* 3 EXISTS"), None);
    }

    #[test]
    fn days_and_times() {
        let at = came("(INTERNALDATE \" 4-Dec-2026 10:20:30 +0530\" UID 1)").unwrap();
        assert_eq!(at, millis(&json!("2026-12-04T04:50:30Z")).unwrap());
        assert_eq!(day(at), "04-Dec-2026");
        let bad = [
            "",
            "INTERNALDATE \"4-Foo-2026 1:2:3 +0000\"",
            "INTERNALDATE \"x\"",
        ];
        for bad in bad {
            assert!(came(bad).is_none(), "{bad}");
        }
    }
}
