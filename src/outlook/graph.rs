//! Native public client. Only talk to Microsoft after an explicit connection.
//! Keep tokens off disk outside Keychain and never include provider responses in errors.
use super::{Connection, Mail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    ffi::{CStr, CString, c_char},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    ptr,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use url::{Url, form_urlencoded};

const TOKEN: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";
const AUTH: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const SCOPE: &str = "https://graph.microsoft.com/Mail.ReadBasic offline_access";
const QUERY: &str = "https://graph.microsoft.com/v1.0/me/messages?$filter=flag/flagStatus%20eq%20%27flagged%27&$select=id,subject,flag,webLink,parentFolderId&$top=100";
const DENIED: &str = "Microsoft sign-in was declined or access is restricted. Work accounts may need administrator approval.";
const INVALID: &str = "Unexpected Microsoft response. Previous results kept.";
const NETWORK: &str = "Microsoft is unavailable. Check your connection and try again.";
const PLATFORM: &str = "Microsoft treated this as a web app. Under Authentication, remove the Web address and add http://localhost under Mobile and desktop applications.";
const UNKNOWN_APP: &str = "Microsoft couldn’t find this app. Copy the Application (client) ID again.";
const UNFINISHED: &str = "Sign-in expired before it finished. Please try again.";
const CHECK_SETUP: &str = "Check the Microsoft app ID, localhost redirect and account consent. Sign in again if access expired.";
const REAUTH: &str = "Microsoft sign-in expired. Disconnect, then sign in again.";

unsafe extern "C" {
    fn vt_random(bytes: *mut u8, n: usize) -> bool;
    fn vt_digest(input: *const u8, n: u32, out: *mut u8);
    fn vt_request(
        url: *const c_char,
        token: *const c_char,
        form: *const c_char,
        status: *mut i32,
        retry: *mut i32,
    ) -> *mut c_char;
    fn vt_key(
        account: *const c_char,
        action: i32,
        value: *const c_char,
        out: *mut *mut c_char,
    ) -> i32;
    fn vt_open(url: *const c_char) -> bool;
}

#[derive(Debug)]
pub(super) struct Failure {
    pub message: &'static str,
    pub wait: u64,
}
impl From<&'static str> for Failure {
    fn from(message: &'static str) -> Self {
        Self {
            message,
            // Trying again won't help until the sign-in or registration changes.
            wait: if [DENIED, REAUTH, PLATFORM, UNKNOWN_APP].contains(&message) {
                0
            } else {
                300
            },
        }
    }
}
type Result<T> = std::result::Result<T, Failure>;

fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    if !unsafe { vt_random(bytes.as_mut_ptr(), 32) } {
        return Err("Unable to start sign-in securely.".into());
    }
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}
fn challenge(value: &str) -> String {
    let mut bytes = [0u8; 32];
    unsafe { vt_digest(value.as_ptr(), value.len() as u32, bytes.as_mut_ptr()) }
    URL_SAFE_NO_PAD.encode(bytes)
}
fn take(p: *mut c_char) -> Result<String> {
    if p.is_null() {
        return Err(INVALID.into());
    }
    // The Apple bridge returns an owned, null-terminated string.
    unsafe {
        let s = CStr::from_ptr(p).to_str().map(String::from);
        crate::storage::vt_free(p);
        s.map_err(|_| INVALID.into())
    }
}
fn c(s: &str) -> Result<CString> {
    CString::new(s).map_err(|_| INVALID.into())
}
fn key(id: &str, action: i32, token: Option<&str>) -> Result<Option<String>> {
    let value = token.map(c).transpose()?;
    let mut p = ptr::null_mut();
    let result = unsafe {
        vt_key(
            c(id)?.as_ptr(),
            action,
            value.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
            &mut p,
        )
    };
    if result != 0 {
        return Err("Keychain unavailable. Check access or reconnect Outlook.".into());
    }
    if action == 0 {
        Ok(Some(take(p)?))
    } else {
        Ok(None)
    }
}
pub(super) fn forget(id: &str) -> Result<()> {
    key(id, 2, None).map(|_| ())
}
pub(super) fn save(id: &str, token: &str) -> Result<()> {
    key(id, 1, Some(token)).map(|_| ())
}
fn url_host(s: &str, hosts: &[&str]) -> bool {
    Url::parse(s).is_ok_and(|url| {
        url.scheme() == "https"
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
            && url.host_str().is_some_and(|h| hosts.contains(&h))
    })
}
pub(super) fn open_mail(s: &str) -> Result<()> {
    if !url_host(
        s,
        &[
            "outlook.live.com",
            "outlook.office.com",
            "outlook.office365.com",
            "outlook.cloud.microsoft",
        ],
    ) {
        return Err("Unsupported Outlook link.".into());
    }
    open(s)
}
pub(super) fn open(s: &str) -> Result<()> {
    if unsafe { vt_open(c(s)?.as_ptr()) } {
        Ok(())
    } else {
        Err("Could not open the browser.".into())
    }
}
fn request<T: for<'de> Deserialize<'de>>(
    address: &str,
    bearer: Option<&str>,
    form: Option<&str>,
) -> Result<T> {
    let (mut status, mut retry) = (0, 0);
    let token = bearer.map(c).transpose()?;
    let data = form.map(c).transpose()?;
    let ptr = unsafe {
        vt_request(
            c(address)?.as_ptr(),
            token.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
            data.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
            &mut status,
            &mut retry,
        )
    };
    let body = take(ptr);
    match status{
        200=>serde_json::from_str(&body?).map_err(|_|INVALID.into()),
        429|503=>Err(Failure{message:"Microsoft requested a pause. Refresh will resume automatically.",wait:retry.max(60) as u64}),
        400|401 if form.is_some()=>Err(token_error(&body.unwrap_or_default(),form.is_some_and(|f|f.contains("grant_type=refresh_token"))).into()),
        403=>Err(DENIED.into()),
        401=>Err(REAUTH.into()),
        400..=499=>Err("Microsoft could not read flags for this mailbox. Check its permissions.".into()),
        _=>Err(NETWORK.into())
    }
}
/// Explains a refused token request. Microsoft's own text is read but never shown.
fn token_error(body: &str, refreshing: bool) -> &'static str {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
        #[serde(default)]
        error_codes: Vec<u32>,
    }
    let Ok(refusal) = serde_json::from_str::<Refusal>(body) else {
        return CHECK_SETUP;
    };
    if refusal.error_codes.contains(&7000218) {
        PLATFORM
    } else if refusal.error_codes.contains(&700016) {
        UNKNOWN_APP
    } else if refusal.error == "invalid_grant" {
        if refreshing { REAUTH } else { UNFINISHED }
    } else {
        CHECK_SETUP
    }
}
pub(super) fn valid_id(id: &str) -> bool {
    id.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && id.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit())
}
fn callback(line: &str, state: &str) -> Option<Result<String>> {
    let target = line.strip_prefix("GET /?")?.split_whitespace().next()?;
    let data: Vec<_> = form_urlencoded::parse(target.as_bytes()).collect();
    let single = |name: &str| {
        let mut values = data.iter().filter(|(k, _)| k == name);
        let first = values.next()?.1.to_string();
        values.next().is_none().then_some(first)
    };
    if single("state")?.as_str() != state {
        return None;
    }
    if single("error").is_some() {
        return Some(Err(DENIED.into()));
    }
    Some(
        single("code")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| INVALID.into()),
    )
}

fn authorize(client: &str, cancel: &AtomicBool) -> Result<String> {
    let listener =
        TcpListener::bind(("127.0.0.1", 0)).map_err(|_| "Cannot start local sign-in listener.")?;
    listener.set_nonblocking(true).map_err(|_| NETWORK)?;
    let redirect = format!(
        "http://localhost:{}",
        listener.local_addr().map_err(|_| NETWORK)?.port()
    );
    let state = random()?;
    let verifier = random()?;
    let url = Url::parse_with_params(
        AUTH,
        &[
            ("client_id", client),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("response_mode", "query"),
            ("scope", SCOPE),
            ("state", &state),
            ("prompt", "select_account"),
            ("code_challenge", &challenge(&verifier)),
            ("code_challenge_method", "S256"),
        ],
    )
    .map_err(|_| INVALID)?;
    open(url.as_str())?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(180) && !cancel.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((mut stream, addr)) if addr.ip().is_loopback() => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let mut line = String::new();
                if BufReader::new((&stream).take(16384))
                    .read_line(&mut line)
                    .is_err()
                {
                    continue;
                }
                if let Some(result) = callback(&line, &state) {
                    let _=stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\nReturn to Checkmarkdown to check your connection. You can close this window.");
                    let code = result?;
                    return Ok(form_urlencoded::Serializer::new(String::new())
                        .extend_pairs([
                            ("client_id", client),
                            ("grant_type", "authorization_code"),
                            ("code", &code),
                            ("scope", SCOPE),
                            ("code_verifier", &verifier),
                            ("redirect_uri", &redirect),
                        ])
                        .finish());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(120))
            }
            _ => return Err(NETWORK.into()),
        }
    }
    Err("Sign-in cancelled or timed out.".into())
}
#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    refresh_token: Option<String>,
}
#[derive(Deserialize)]
struct Folder {
    id: String,
}
#[derive(Deserialize)]
struct Page {
    value: Vec<Message>,
    #[serde(rename = "@odata.nextLink")]
    next: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    subject: Option<String>,
    flag: Flag,
    web_link: Option<String>,
    parent_folder_id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Flag {
    flag_status: String,
    due_date_time: Option<Due>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Due {
    date_time: String,
}

fn collect_pages(
    excluded: &[String],
    mut fetch: impl FnMut(&str) -> Result<Page>,
) -> Result<Vec<Mail>> {
    let mut next = Some(QUERY.to_string());
    let mut seen = HashSet::new();
    let mut rows = BTreeMap::new();
    while let Some(address) = next.take() {
        if !url_host(&address, &["graph.microsoft.com"])
            || !address.starts_with("https://graph.microsoft.com/v1.0/me/messages?")
            || seen.len() >= 250
            || !seen.insert(address.clone())
        {
            return Err(INVALID.into());
        }
        let page = fetch(&address)?;
        for msg in page.value {
            if msg.flag.flag_status != "flagged" || excluded.contains(&msg.parent_folder_id) {
                continue;
            }
            if msg.id.is_empty() {
                return Err(INVALID.into());
            }
            let due = msg
                .flag
                .due_date_time
                .and_then(|d| d.date_time.get(..10)?.parse().ok());
            let subject = msg
                .subject
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "(No subject)".into());
            rows.insert(
                msg.id.clone(),
                Mail {
                    id: msg.id,
                    subject,
                    link: msg.web_link,
                    due,
                },
            );
        }
        next = page.next;
    }
    let mut items: Vec<Mail> = rows.into_values().collect();
    items.sort_by_key(|m| (m.due.is_none(), m.due));
    Ok(items)
}

pub(super) struct Sync {
    pub connection: Connection,
    pub refresh: String,
    pub rows: Vec<Mail>,
}
pub(super) fn run(client: &str, existing: Option<Connection>, cancel: &AtomicBool) -> Result<Sync> {
    if !valid_id(client) {
        return Err("Enter the public Microsoft Application (client) ID.".into());
    }
    let mut previous = None;
    let (form, connection) = match existing {
        Some(conn) => {
            previous = key(&conn.key, 0, None)?;
            let form = form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("client_id", client),
                    ("grant_type", "refresh_token"),
                    ("scope", SCOPE),
                    ("refresh_token", previous.as_deref().ok_or(REAUTH)?),
                ])
                .finish();
            (form, conn)
        }
        None => (
            authorize(client, cancel)?,
            Connection {
                client: client.to_string(),
                key: random()?,
                done: Default::default(),
            },
        ),
    };
    let check = || {
        if cancel.load(Ordering::Acquire) {
            Err(Failure::from("Cancelled."))
        } else {
            Ok(())
        }
    };
    check()?;
    let token: Tokens = request(TOKEN, None, Some(&form))?;
    let refresh = token.refresh_token.or(previous).ok_or(REAUTH)?;
    let mut excluded = vec![];
    for folder in ["junkemail", "deleteditems"] {
        check()?;
        let item: Folder = request(
            &format!("https://graph.microsoft.com/v1.0/me/mailFolders/{folder}?$select=id"),
            Some(&token.access_token),
            None,
        )?;
        excluded.push(item.id);
    }
    let rows = collect_pages(&excluded, |s| {
        check()?;
        request(s, Some(&token.access_token), None)
    })?;
    Ok(Sync {
        connection,
        refresh,
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sign_in_response_is_bound_to_our_session() {
        assert!(callback("GET /?state=bad&code=ok HTTP/1.1", "good").is_none());
        assert!(callback("GET /?state=good&state=bad&code=ok HTTP/1.1", "good").is_none());
        assert_eq!(
            callback("GET /?state=good&code=a%2Bb HTTP/1.1", "good")
                .unwrap()
                .unwrap(),
            "a+b"
        );
        assert!(
            callback("GET /?state=good&error=access_denied HTTP/1.1", "good")
                .unwrap()
                .is_err()
        );
        assert!(valid_id("12345678-1234-1234-abcd-0123456789ab"));
        assert!(!valid_id("guess"));
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_ne!(random().unwrap(), random().unwrap());
    }
    #[test]
    fn refused_sign_in_explains_the_fix_without_provider_text() {
        let body = |error: &str, code: u32| {
            format!(r#"{{"error":"{error}","error_codes":[{code}],"error_description":"private"}}"#)
        };
        for (text, refreshing, expected) in [
            (body("invalid_client", 7000218), false, PLATFORM),
            (body("unauthorized_client", 700016), false, UNKNOWN_APP),
            (body("invalid_grant", 70008), false, UNFINISHED),
            (body("invalid_grant", 700082), true, REAUTH),
            ("not json".into(), false, CHECK_SETUP),
        ] {
            let message = token_error(&text, refreshing);
            assert_eq!(message, expected);
            assert!(!message.contains("private"));
        }
        assert_eq!(Failure::from(PLATFORM).wait, 0);
    }
    fn sample() -> Page {
        serde_json::from_str(r#"{"value":[
        {"id":"a","subject":"Follow up","flag":{"flagStatus":"flagged","dueDateTime":{"dateTime":"2027-01-05T00:00:00"}},"parentFolderId":"ok"},
        {"id":"b","subject":"Hidden","flag":{"flagStatus":"complete"},"parentFolderId":"ok"},
        {"id":"c","flag":{"flagStatus":"flagged"},"parentFolderId":"junk"}]}"#).unwrap()
    }
    #[test]
    fn page_merge_deduplicates_and_filters() {
        let mut n = 0;
        let rows = collect_pages(&["junk".into()], |_| {
            n += 1;
            let mut page = sample();
            if n == 1 {
                page.next = Some("https://graph.microsoft.com/v1.0/me/messages?$skip=100".into())
            }
            Ok(page)
        })
        .unwrap();
        assert_eq!(n, 2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].due.unwrap().to_string(), "2027-01-05");
    }
    #[test]
    fn partial_refresh_and_bad_next_links_fail_closed() {
        for link in [
            "https://other.example/path",
            QUERY,
            "https://graph.microsoft.com/v1.0/me/messages?$skip=12",
        ] {
            let mut n = 0;
            let result = collect_pages(&[], |_| {
                n += 1;
                if n > 1 {
                    return Err(NETWORK.into());
                }
                let mut page = sample();
                page.next = Some(link.into());
                Ok(page)
            });
            assert!(result.is_err());
            if link.contains("other.example") {
                assert_eq!(n, 1)
            }
        }
    }
}
