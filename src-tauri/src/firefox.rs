//! Sign in to YouTube Music through Firefox.
//!
//! Google's sign-in is opened in the user's own Firefox (where their passwords
//! and passkeys live). Once Firefox holds a YouTube session, the Google and
//! YouTube cookies are copied from Firefox's profile into the library webview.
//! Only cookies for google.com and youtube.com (and their subdomains) are read,
//! and cookie values are never logged.

use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::webview::cookie::{time::OffsetDateTime, Cookie, SameSite};

/// Domains whose cookies make up a Google/YouTube session.
const DOMAINS: &[&str] = &["youtube.com", "google.com"];

/// Cookies that only exist once the browser is signed in to YouTube.
const SIGNED_IN_MARKERS: &[&str] = &["SAPISID", "__Secure-3PAPISID"];

#[derive(Debug, Clone)]
pub struct FirefoxCookie {
    pub name: String,
    pub value: String,
    /// Firefox's host column: `.youtube.com` for domain cookies,
    /// `music.youtube.com` for host-only ones.
    pub host: String,
    pub path: String,
    /// Unix seconds; 0 for session cookies.
    pub expiry: i64,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: i64,
}

fn wanted_host(host: &str) -> bool {
    let bare = host.trim_start_matches('.');
    DOMAINS
        .iter()
        .any(|d| bare == *d || bare.ends_with(&format!(".{d}")))
}

/// Firefox's data directory for this OS.
fn firefox_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    return home.map(|h| h.join("Library/Application Support/Firefox"));
    #[cfg(target_os = "windows")]
    return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Mozilla").join("Firefox"));
    #[cfg(all(unix, not(target_os = "macos")))]
    return home.map(|h| h.join(".mozilla/firefox"));
}

/// The profile Firefox opens by default (from profiles.ini), falling back to
/// the profile whose cookie database changed most recently.
pub fn default_profile() -> Option<PathBuf> {
    let root = firefox_root()?;
    profile_from_ini(&root).or_else(|| newest_profile(&root))
}

fn profile_from_ini(root: &Path) -> Option<PathBuf> {
    let ini = fs::read_to_string(root.join("profiles.ini")).ok()?;
    let mut section = String::new();
    let mut install_default: Option<String> = None;
    // (path, is_relative, is_default) per [ProfileN]
    let mut profiles: Vec<(String, bool, bool)> = Vec::new();
    for line in ini.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.to_string();
            if section.starts_with("[Profile") {
                profiles.push((String::new(), true, false));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if section.starts_with("[Install") && key == "Default" {
            install_default.get_or_insert_with(|| value.to_string());
        } else if section.starts_with("[Profile") {
            if let Some(p) = profiles.last_mut() {
                match key {
                    "Path" => p.0 = value.to_string(),
                    "IsRelative" => p.1 = value == "1",
                    "Default" => p.2 = value == "1",
                    _ => {}
                }
            }
        }
    }
    let resolve = |path: &str, relative: bool| {
        let p = if relative { root.join(path) } else { PathBuf::from(path) };
        p.join("cookies.sqlite").exists().then_some(p)
    };
    if let Some(path) = install_default.as_deref().and_then(|p| resolve(p, true)) {
        return Some(path);
    }
    profiles
        .iter()
        .filter(|p| p.2)
        .find_map(|p| resolve(&p.0, p.1))
}

fn newest_profile(root: &Path) -> Option<PathBuf> {
    fs::read_dir(root.join("Profiles"))
        .ok()?
        .flatten()
        .filter_map(|e| {
            let modified = e.path().join("cookies.sqlite").metadata().ok()?.modified().ok()?;
            Some((modified, e.path()))
        })
        .max_by_key(|(m, _)| *m)
        .map(|(_, p)| p)
}

/// Read the Google/YouTube cookies of a Firefox profile.
///
/// Firefox keeps `cookies.sqlite` open (in WAL mode), so the database and its
/// WAL are copied to a private temp folder and read from there.
pub fn read_cookies(profile: &Path) -> Result<Vec<FirefoxCookie>, String> {
    let temp = std::env::temp_dir().join(format!(
        "ytamp-ff-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
    ));
    fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let result = (|| {
        for suffix in ["", "-wal"] {
            let src = profile.join(format!("cookies.sqlite{suffix}"));
            if src.exists() {
                fs::copy(&src, temp.join(format!("cookies.sqlite{suffix}"))).map_err(|e| e.to_string())?;
            }
        }
        query_cookies(&temp.join("cookies.sqlite"))
    })();
    let _ = fs::remove_dir_all(&temp);
    result
}

fn query_cookies(db: &Path) -> Result<Vec<FirefoxCookie>, String> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| format!("could not open Firefox cookies: {e}"))?;
    // originAttributes = '' skips container tabs and partitioned (third-party) cookies.
    let mut stmt = conn
        .prepare(
            "SELECT name, value, host, path, expiry, isSecure, isHttpOnly, sameSite
             FROM moz_cookies WHERE originAttributes = ''",
        )
        .map_err(|e| format!("unexpected Firefox cookie format: {e}"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let rows = stmt
        .query_map([], |r| {
            let mut expiry: i64 = r.get(4)?;
            // Newer Firefox versions store milliseconds.
            if expiry > 100_000_000_000 {
                expiry /= 1000;
            }
            Ok(FirefoxCookie {
                name: r.get(0)?,
                value: r.get(1)?,
                host: r.get(2)?,
                path: r.get(3)?,
                expiry,
                secure: r.get::<_, i64>(5)? != 0,
                http_only: r.get::<_, i64>(6)? != 0,
                same_site: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?;
    Ok(rows
        .flatten()
        .filter(|c| wanted_host(&c.host) && (c.expiry == 0 || c.expiry > now))
        .collect())
}

/// True when the cookies contain a signed-in YouTube session.
pub fn is_signed_in(cookies: &[FirefoxCookie]) -> bool {
    cookies.iter().any(|c| {
        SIGNED_IN_MARKERS.contains(&c.name.as_str()) && c.host.trim_start_matches('.') == "youtube.com"
    })
}

/// Convert to the cookie type Tauri sets on the webview.
pub fn to_webview_cookie(c: &FirefoxCookie) -> Cookie<'static> {
    // `Cookie::domain()` strips one leading dot, and WebKit treats a dotless
    // domain as host-only. Domain cookies (".youtube.com") therefore get an
    // extra dot so WebKit receives ".youtube.com" and sends them to
    // music.youtube.com too.
    let domain = if c.host.starts_with('.') { format!(".{}", c.host) } else { c.host.clone() };
    let mut builder = Cookie::build((c.name.clone(), c.value.clone()))
        .domain(domain)
        .path(if c.path.is_empty() { "/".to_string() } else { c.path.clone() })
        .secure(c.secure);
    // wry adds WebKit's "HttpOnly" property whenever the flag is set, and
    // WebKit treats the property's presence as HttpOnly even when it is
    // "FALSE". YouTube's scripts must read SAPISID, so only set it when true.
    if c.http_only {
        builder = builder.http_only(true);
    }
    if c.expiry > 0 {
        if let Ok(at) = OffsetDateTime::from_unix_timestamp(c.expiry) {
            builder = builder.expires(at);
        }
    }
    builder = match c.same_site {
        1 => builder.same_site(SameSite::Lax),
        2 => builder.same_site(SameSite::Strict),
        _ if c.secure => builder.same_site(SameSite::None),
        _ => builder,
    };
    builder.build()
}

/// Is Firefox installed?
pub fn installed() -> bool {
    #[cfg(target_os = "macos")]
    return std::process::Command::new("open")
        .args(["-Ra", "Firefox"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    #[cfg(not(target_os = "macos"))]
    return default_profile().is_some();
}

/// Open a URL in Firefox.
pub fn open(url: &str) -> bool {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").args(["-a", "Firefox", url]).status();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd").args(["/C", "start", "", "firefox", url]).status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("firefox").arg(url).status();
    status.map(|s| s.success()).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_profile(rows: &[(&str, &str, &str, i64, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ytamp-test-{}-{}", std::process::id(), rows.len()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let conn = Connection::open(dir.join("cookies.sqlite")).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '',
               name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER,
               creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0,
               sameSite INTEGER DEFAULT 0, schemeMap INTEGER DEFAULT 0);",
        )
        .unwrap();
        for (name, host, path, expiry, origin) in rows {
            conn.execute(
                "INSERT INTO moz_cookies (originAttributes, name, value, host, path, expiry, isSecure, isHttpOnly, sameSite)
                 VALUES (?1, ?2, 'v', ?3, ?4, ?5, 1, 1, 0)",
                rusqlite::params![origin, name, host, path, expiry],
            )
            .unwrap();
        }
        // Leave the connection open so the rows sit in the WAL, as with a running Firefox.
        std::mem::forget(conn);
        dir
    }

    #[test]
    fn reads_only_google_and_youtube_session_cookies() {
        let future = 4_000_000_000i64;
        let dir = fake_profile(&[
            ("SAPISID", ".youtube.com", "/", future, ""),
            ("PREF", ".youtube.com", "/", future * 1000, ""), // milliseconds
            ("SID", ".google.com", "/", future, ""),
            ("__Host-3PLSID", "accounts.google.com", "/", future, ""),
            ("evil", ".notyoutube.com", "/", future, ""),
            ("other", ".example.com", "/", future, ""),
            ("old", ".youtube.com", "/", 1, ""),
            ("contained", ".youtube.com", "/", future, "^userContextId=1"),
        ]);
        let cookies = read_cookies(&dir).unwrap();
        let mut names: Vec<_> = cookies.iter().map(|c| c.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["PREF", "SAPISID", "SID", "__Host-3PLSID"]);
        assert!(cookies.iter().all(|c| c.expiry < 10_000_000_000));
        assert!(is_signed_in(&cookies));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn webkit_gets_dotted_domain_for_domain_cookies() {
        let c = FirefoxCookie {
            name: "SAPISID".into(),
            value: "v".into(),
            host: ".youtube.com".into(),
            path: "/".into(),
            expiry: 4_000_000_000,
            secure: true,
            http_only: false,
            same_site: 0,
        };
        assert_eq!(to_webview_cookie(&c).domain(), Some(".youtube.com"));
        assert_eq!(to_webview_cookie(&c).http_only(), None, "must not mark readable cookies HttpOnly");
        let host_only = FirefoxCookie { host: "accounts.google.com".into(), ..c };
        assert_eq!(to_webview_cookie(&host_only).domain(), Some("accounts.google.com"));
    }

    #[test]
    fn not_signed_in_without_markers() {
        let c = FirefoxCookie {
            name: "PREF".into(),
            value: "v".into(),
            host: ".youtube.com".into(),
            path: "/".into(),
            expiry: 0,
            secure: true,
            http_only: false,
            same_site: 0,
        };
        assert!(!is_signed_in(&[c]));
    }
}
