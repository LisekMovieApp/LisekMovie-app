//! Faza 37: which application and device a request comes from.
//!
//! A client *declares* who it is; nothing here is proof, and nothing here
//! decides access. The sources, most specific first:
//!
//! 1. `X-Lisek-Client`, `X-Lisek-Client-Version`, `X-Lisek-Platform`,
//!    `X-Lisek-Os-Version`, `X-Lisek-Arch`, `X-Lisek-Device-Id`,
//!    `X-Lisek-Device-Name` (new clients);
//! 2. the informational fields of `Authorization: LisekMovie Client="…",
//!    Device="…", DeviceId="…", Version="…", Token="…"` — every app released
//!    before Faza 37 already sends them, so old installations are named
//!    correctly without an update;
//! 3. the login body (`client`, `device`, `device_id`, `client_version`);
//! 4. the `User-Agent`: browsers become "Web", HTTP libraries of the apps
//!    (OkHttp, ExoPlayer, CFNetwork, the desktop app's own agent) become an
//!    unknown client with a guessed platform ("Nieznany klient (Android?)").
//!
//! Every value is trimmed, stripped of control and markup characters and
//! capped, so it is safe in logs, HTML and CSV.

use serde::Serialize;

use crate::client::{Platform, classify};

/// The application family, the dimension of the statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum App {
    Web,
    Android,
    #[serde(rename = "androidtv")]
    AndroidTv,
    Desktop,
    Ios,
    /// A script or an API key client that named itself.
    Api,
    Unknown,
}

impl App {
    pub const ALL: [App; 7] = [Self::Web, Self::Android, Self::AndroidTv, Self::Desktop, Self::Ios, Self::Api, Self::Unknown];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Android => "android",
            Self::AndroidTv => "androidtv",
            Self::Desktop => "desktop",
            Self::Ios => "ios",
            Self::Api => "api",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == value)
    }
}

/// Limits of the stored values (characters).
pub const MAX_CLIENT: usize = 64;
pub const MAX_VERSION: usize = 32;
pub const MAX_OS: usize = 64;
pub const MAX_ARCH: usize = 16;
pub const MAX_DEVICE_ID: usize = 64;
pub const MAX_DEVICE_NAME: usize = 64;

/// What one request declared, field by field (already split out of the
/// headers; see [`Declared::from_headers`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Declared {
    pub client: Option<String>,
    pub version: Option<String>,
    pub platform: Option<String>,
    pub os_version: Option<String>,
    pub arch: Option<String>,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
}

impl Declared {
    /// Reads the `X-Lisek-*` headers and the `Authorization` fields
    /// through `get(name)` (lower-case header names). The headers win.
    pub fn from_headers<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Self {
        let auth = get("authorization").map(auth_fields).unwrap_or_default();
        let field = |header: &str, key: &str| {
            get(header).map(str::to_owned).or_else(|| auth.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.clone()))
        };
        Self {
            client: field("x-lisek-client", "client"),
            version: field("x-lisek-client-version", "version"),
            platform: field("x-lisek-platform", "platform"),
            os_version: field("x-lisek-os-version", "os"),
            arch: field("x-lisek-arch", "arch"),
            device_id: field("x-lisek-device-id", "deviceid"),
            device_name: field("x-lisek-device-name", "device"),
        }
    }

    /// Fills what is missing from `other` (e.g. the login body).
    pub fn or(mut self, other: Declared) -> Self {
        fn pick(a: &mut Option<String>, b: Option<String>) {
            if a.as_deref().is_none_or(|v| clean(v, 1).is_empty()) {
                *a = b;
            }
        }
        pick(&mut self.client, other.client);
        pick(&mut self.version, other.version);
        pick(&mut self.platform, other.platform);
        pick(&mut self.os_version, other.os_version);
        pick(&mut self.arch, other.arch);
        pick(&mut self.device_id, other.device_id);
        pick(&mut self.device_name, other.device_name);
        self
    }
}

/// The informational `key=value` pairs of a `LisekMovie …` authorization
/// header, without the token.
fn auth_fields(value: &str) -> Vec<(String, String)> {
    let Some(rest) = value.strip_prefix("LisekMovie ") else {
        return Vec::new();
    };
    rest.split(',')
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=')?;
            let k = k.trim();
            (!k.eq_ignore_ascii_case("token")).then(|| (k.to_owned(), v.trim().trim_matches('"').to_owned()))
        })
        .collect()
}

/// Who a request comes from, normalised.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Identity {
    pub app: App,
    /// The application's own name as declared (cleaned), e.g.
    /// `LisekMovie Android`; for browsers `Web`.
    pub client: String,
    /// `android`, `androidtv`, `windows`, `linux`, `macos`, `ios`,
    /// `smart_tv`, `other` or `unknown` (the operating system family).
    pub platform: String,
    pub version: Option<String>,
    pub os_version: Option<String>,
    /// `x86`, `x64`, `arm`, `arm64` or the declared value.
    pub arch: Option<String>,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    /// Browser family for the web app.
    pub browser: Option<String>,
    /// The app and platform are a guess from the User-Agent ("Android?").
    pub guessed: bool,
}

impl Identity {
    pub fn unknown() -> Self {
        Self {
            app: App::Unknown,
            client: String::new(),
            platform: "unknown".into(),
            version: None,
            os_version: None,
            arch: None,
            device_id: None,
            device_name: None,
            browser: None,
            guessed: false,
        }
    }
}

/// Removes control characters and `<>"'\`` (log and markup injection),
/// collapses whitespace and caps the length.
pub fn clean(value: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in value.chars() {
        if c == ' ' || c == '\t' {
            space = !out.is_empty();
            continue;
        }
        if c.is_control() || c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | '\\') || is_invisible(c) {
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
        if out.chars().count() >= max {
            break;
        }
    }
    out
}

/// Bidirectional overrides and zero-width characters (spoofed names).
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

fn opt(value: Option<&str>, max: usize) -> Option<String> {
    value.map(|v| clean(v, max)).filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("unknown"))
}

/// A device id: letters, digits and `-_.:` only (anything else makes it
/// unusable rather than "cleaned" into a collision).
fn device_id(value: Option<&str>) -> Option<String> {
    let v = value?.trim();
    (!v.is_empty()
        && v.len() <= MAX_DEVICE_ID
        && !v.eq_ignore_ascii_case("unknown")
        && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')))
    .then(|| v.to_owned())
}

/// A version: `0.4.2`, `1.0.0-beta.3+45` style, up to 32 characters.
fn version(value: Option<&str>) -> Option<String> {
    let v = value?.trim().trim_start_matches(['v', 'V']);
    (!v.is_empty() && v.len() <= MAX_VERSION && v.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+' | '_')))
        .then(|| v.to_owned())
}

/// The declared platform as one of the known values.
pub fn normalize_platform(value: &str) -> Option<&'static str> {
    let v = value.trim().to_ascii_lowercase().replace([' ', '-', '_'], "");
    Some(match v.as_str() {
        "android" => "android",
        "androidtv" | "googletv" | "firetv" | "tv" => "androidtv",
        "windows" | "win" | "win32" | "win64" => "windows",
        "linux" => "linux",
        "macos" | "mac" | "osx" | "macosx" | "darwin" => "macos",
        "ios" | "ipados" | "iphone" | "ipad" => "ios",
        "web" | "browser" => "web",
        _ => return None,
    })
}

/// The declared architecture, normalised.
pub fn normalize_arch(value: &str) -> Option<String> {
    let v = value.trim().to_ascii_lowercase();
    let known = match v.as_str() {
        "x86_64" | "amd64" | "x64" | "x86-64" => "x64",
        "aarch64" | "arm64" | "arm64-v8a" | "armv8" => "arm64",
        "x86" | "i386" | "i686" | "ia32" => "x86",
        "arm" | "armv7" | "armv7l" | "armeabi-v7a" | "armhf" => "arm",
        "universal" => "universal",
        _ => "",
    };
    if !known.is_empty() {
        return Some(known.to_owned());
    }
    Some(clean(&v, MAX_ARCH)).filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// Device names that are television sets (an old Android app does not say
/// "Android TV" itself).
const TV_DEVICE_MARKERS: [&str; 9] = ["shield", "android tv", "google tv", "chromecast", "bravia", "aft", "mibox", "mi box", "tv box"];

/// Turns what a request declared plus its `User-Agent` into an identity.
pub fn identify(declared: &Declared, user_agent: Option<&str>) -> Identity {
    let client = opt(declared.client.as_deref(), MAX_CLIENT);
    let platform_declared = declared.platform.as_deref().and_then(normalize_platform);
    let device_name = opt(declared.device_name.as_deref(), MAX_DEVICE_NAME);
    let mut id = Identity {
        app: App::Unknown,
        client: client.clone().unwrap_or_default(),
        platform: "unknown".into(),
        version: version(declared.version.as_deref()),
        os_version: opt(declared.os_version.as_deref(), MAX_OS),
        arch: declared.arch.as_deref().and_then(normalize_arch),
        device_id: device_id(declared.device_id.as_deref()),
        device_name,
        browser: None,
        guessed: false,
    };
    let ua = classify(user_agent);
    let ua_lower = user_agent.unwrap_or_default().to_ascii_lowercase();

    if let Some(name) = client.as_deref() {
        let n = name.to_ascii_lowercase();
        let tv_device = id.device_name.as_deref().map(str::to_ascii_lowercase).is_some_and(|d| TV_DEVICE_MARKERS.iter().any(|m| d.contains(m)));
        id.app = if n.contains("android tv") || n.contains("androidtv") || platform_declared == Some("androidtv") {
            App::AndroidTv
        } else if n.contains("android") {
            if tv_device { App::AndroidTv } else { App::Android }
        } else if n.contains("desktop") || matches!(platform_declared, Some("windows" | "linux" | "macos")) {
            App::Desktop
        } else if n.contains("ios") || n.contains("iphone") || n.contains("ipad") {
            App::Ios
        } else if n == "web" || n.starts_with("web ") || n.contains("lisekmovie web") || platform_declared == Some("web") {
            App::Web
        } else {
            App::Api
        };
        id.platform = match (id.app, platform_declared) {
            (App::AndroidTv, _) => "androidtv".into(),
            (App::Android, _) => "android".into(),
            (App::Ios, _) => "ios".into(),
            (_, Some(p)) if p != "web" => p.into(),
            (App::Web, _) => browser_platform(&ua),
            _ => "unknown".into(),
        };
        if id.app == App::Web {
            id.browser = ua.browser.map(str::to_owned);
        }
        return id;
    }

    // Nothing declared: the User-Agent.
    if let Some(v) = ua_lower.strip_prefix("lisekmovie-desktop/") {
        id.app = App::Desktop;
        id.client = "LisekMovie Desktop".into();
        id.version = id.version.or_else(|| version(Some(v.split_whitespace().next().unwrap_or_default())));
        id.guessed = true;
    } else if ua.browser.is_some() && ua_lower.starts_with("mozilla/") {
        id.app = App::Web;
        id.client = "Web".into();
        id.platform = browser_platform(&ua);
        id.browser = ua.browser.map(str::to_owned);
    } else if ua_lower.contains("okhttp") || ua_lower.contains("exoplayer") || ua_lower.contains("dalvik") {
        id.platform = "android".into();
        id.guessed = true;
    } else if ua_lower.contains("cfnetwork") || ua_lower.contains("darwin/") {
        id.platform = "ios".into();
        id.guessed = true;
    } else if ua_lower.contains("electron") || ua_lower.contains("tauri") || ua_lower.contains("reqwest") {
        id.platform = match ua.platform {
            Platform::Windows => "windows",
            Platform::Macos => "macos",
            Platform::Linux => "linux",
            _ => "unknown",
        }
        .into();
        id.guessed = true;
    }
    id
}

fn browser_platform(ua: &crate::client::ClientInfo) -> String {
    match ua.platform {
        Platform::SmartTv => "smart_tv".into(),
        p => p.as_str().to_owned(),
    }
}

/// Compares dotted versions numerically (`0.10.0` > `0.9.3`); suffixes
/// after `-`/`+` are ignored. `None` when either is not a version.
pub fn compare_versions(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    fn parts(v: &str) -> Option<Vec<u64>> {
        let core = v.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
        core.split('.').map(|p| p.parse().ok()).collect()
    }
    let (mut x, mut y) = (parts(a)?, parts(b)?);
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    Some(x.cmp(&y))
}

/// Shortens an address for display and storage: IPv4 keeps three octets
/// (`192.168.1.x`), IPv6 the first 48 bits; `full` keeps it as is. Private
/// and loopback addresses are marked so the panel can say "sieć lokalna".
pub fn short_ip(ip: std::net::IpAddr, full: bool) -> String {
    use std::net::IpAddr;
    if full {
        return ip.to_string();
    }
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.{}.x", o[0], o[1], o[2])
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return short_ip(IpAddr::V4(v4), false);
            }
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}::", s[0], s[1], s[2])
        }
    }
}

/// Loopback, private (RFC 1918, ULA) or link-local.
pub fn is_local(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])),
        IpAddr::V6(v6) => {
            v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80 || v6.to_ipv4_mapped().is_some_and(|v4| is_local(IpAddr::V4(v4)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> Declared {
        Declared::from_headers(|name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v))
    }

    #[test]
    fn new_headers_win_over_the_authorization_fields() {
        let d = headers(&[
            ("x-lisek-client", "LisekMovie Android TV"),
            ("x-lisek-client-version", "0.5.0"),
            ("x-lisek-platform", "androidtv"),
            ("x-lisek-arch", "aarch64"),
            ("x-lisek-device-id", "3f2a-11"),
            ("x-lisek-device-name", "Salon - Shield TV"),
            ("authorization", r#"LisekMovie Client="LisekMovie Android", Version="0.4.0", Token="secret""#),
        ]);
        let id = identify(&d, Some("okhttp/4.12.0"));
        assert_eq!(id.app, App::AndroidTv);
        assert_eq!(id.platform, "androidtv");
        assert_eq!(id.version.as_deref(), Some("0.5.0"));
        assert_eq!(id.arch.as_deref(), Some("arm64"));
        assert_eq!(id.device_id.as_deref(), Some("3f2a-11"));
        assert_eq!(id.device_name.as_deref(), Some("Salon - Shield TV"));
        assert!(!id.guessed);
    }

    #[test]
    fn old_apps_are_named_from_their_authorization_header() {
        let d = headers(&[("authorization", r#"LisekMovie Client="LisekMovie Desktop", Device="pc", DeviceId="abc", Version="0.4.2", Token="t""#)]);
        let id = identify(&d, Some("LisekMovie-Desktop/0.4.2"));
        assert_eq!((id.app, id.version.as_deref(), id.device_id.as_deref()), (App::Desktop, Some("0.4.2"), Some("abc")));
        let d = headers(&[("authorization", r#"LisekMovie Client="LisekMovie iOS", Device="iPhone", DeviceId="x", Version="0.1.0", Token="t""#)]);
        assert_eq!(identify(&d, None).app, App::Ios);
        let d = headers(&[("authorization", r#"LisekMovie Client="LisekMovie Android", Device="NVIDIA SHIELD Android TV", DeviceId="x", Version="0.4.0", Token="t""#)]);
        assert_eq!(identify(&d, None).app, App::AndroidTv, "a TV recognised by its device name");
        let d = headers(&[("authorization", r#"LisekMovie Client="LisekMovie Android", Device="Google Pixel 8", Token="t""#)]);
        assert_eq!(identify(&d, None).app, App::Android);
    }

    #[test]
    fn the_token_is_never_a_field() {
        let d = headers(&[("authorization", r#"LisekMovie Token="secret", Client="Web""#)]);
        assert!(format!("{d:?}").find("secret").is_none());
    }

    #[test]
    fn user_agent_fallbacks() {
        let none = Declared::default();
        let web = identify(&none, Some("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36"));
        assert_eq!((web.app, web.platform.as_str(), web.browser.as_deref()), (App::Web, "windows", Some("chrome")));
        let android = identify(&none, Some("okhttp/4.12.0"));
        assert_eq!((android.app, android.platform.as_str(), android.guessed), (App::Unknown, "android", true));
        let exo = identify(&none, Some("LisekMovie/0.4 (Linux;Android 14) ExoPlayerLib/1.4.1"));
        assert_eq!(exo.platform, "android");
        let ios = identify(&none, Some("LisekMovie/1 CFNetwork/1498.700.2 Darwin/23.6.0"));
        assert_eq!((ios.app, ios.platform.as_str()), (App::Unknown, "ios"));
        let desktop = identify(&none, Some("LisekMovie-Desktop/0.4.2"));
        assert_eq!((desktop.app, desktop.version.as_deref()), (App::Desktop, Some("0.4.2")));
        let nothing = identify(&none, None);
        assert_eq!((nothing.app, nothing.platform.as_str(), nothing.guessed), (App::Unknown, "unknown", false));
        assert_eq!(identify(&none, Some("curl/8.5.0")).app, App::Unknown);
    }

    #[test]
    fn web_declares_itself() {
        let d = headers(&[("authorization", r#"LisekMovie Client="Web", DeviceId="b5", Token="t""#)]);
        let id = identify(&d, Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_6) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"));
        assert_eq!((id.app, id.platform.as_str(), id.browser.as_deref()), (App::Web, "macos", Some("safari")));
    }

    #[test]
    fn values_are_sanitised_and_capped() {
        assert_eq!(clean("  <script>alert(1)</script>\n\r", 64), "scriptalert(1)/script");
        assert_eq!(clean("a\u{202E}b\u{200B}c", 64), "abc");
        assert_eq!(clean("a   b\tc", 64), "a b c");
        assert_eq!(clean(&"x".repeat(500), MAX_DEVICE_NAME).len(), MAX_DEVICE_NAME);
        let d = Declared {
            client: Some("LisekMovie Desktop".into()),
            version: Some("1.0; DROP TABLE".into()),
            device_id: Some("../../etc".into()),
            device_name: Some("Salon\nFAKE LOG LINE".into()),
            platform: Some("windows".into()),
            arch: Some("x86_64".into()),
            ..Declared::default()
        };
        let id = identify(&d, None);
        assert_eq!(id.version, None, "an invalid version is dropped");
        assert_eq!(id.device_id, None, "an id with path characters is dropped");
        assert_eq!(id.device_name.as_deref(), Some("SalonFAKE LOG LINE"));
        assert_eq!((id.platform.as_str(), id.arch.as_deref()), ("windows", Some("x64")));
        assert_eq!(identify(&Declared { client: Some("unknown".into()), ..Declared::default() }, None).app, App::Unknown);
    }

    #[test]
    fn platform_and_arch_normalisation() {
        assert_eq!(normalize_platform("Android TV"), Some("androidtv"));
        assert_eq!(normalize_platform("Darwin"), Some("macos"));
        assert_eq!(normalize_platform("BeOS"), None);
        assert_eq!(normalize_arch("AMD64").as_deref(), Some("x64"));
        assert_eq!(normalize_arch("armeabi-v7a").as_deref(), Some("arm"));
        assert_eq!(normalize_arch("riscv64").as_deref(), Some("riscv64"));
        assert_eq!(normalize_arch("<x>").as_deref(), Some("x"));
    }

    #[test]
    fn login_body_fills_the_gaps() {
        let header = headers(&[("x-lisek-client", "LisekMovie iOS")]);
        let body = Declared { device_id: Some("dev-1".into()), version: Some("0.2.0".into()), client: Some("ignored".into()), ..Declared::default() };
        let d = header.or(body);
        assert_eq!(d.client.as_deref(), Some("LisekMovie iOS"));
        assert_eq!(d.device_id.as_deref(), Some("dev-1"));
    }

    #[test]
    fn versions_compare_numerically() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_versions("0.10.0", "0.9.3"), Some(Greater));
        assert_eq!(compare_versions("1.0", "1.0.0"), Some(Equal));
        assert_eq!(compare_versions("v0.4.2-beta", "0.4.2"), Some(Equal));
        assert_eq!(compare_versions("abc", "1"), None);
    }

    #[test]
    fn addresses_are_shortened() {
        assert_eq!(short_ip("192.168.1.23".parse().unwrap(), false), "192.168.1.x");
        assert_eq!(short_ip("2001:db8:1:2:3:4:5:6".parse().unwrap(), false), "2001:db8:1::");
        assert_eq!(short_ip("::ffff:10.0.0.5".parse().unwrap(), false), "10.0.0.x");
        assert_eq!(short_ip("8.8.8.8".parse().unwrap(), true), "8.8.8.8");
        assert!(is_local("192.168.1.2".parse().unwrap()));
        assert!(is_local("fd00::1".parse().unwrap()));
        assert!(!is_local("8.8.8.8".parse().unwrap()));
    }
}
