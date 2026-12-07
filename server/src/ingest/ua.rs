const UNKNOWN: &str = "unknown";

const BOT_TOKENS: &[&str] = &[
    "bot",
    "crawler",
    "spider",
    "scanner",
    "scan/",
    "slurp",
    "bingpreview",
    "facebookexternalhit",
    "headlesschrome",
    "phantomjs",
    "lighthouse",
    "pagespeed",
    "pingdom",
    "uptime",
    "monitor",
    "curl/",
    "wget/",
    "python-requests",
    "python-urllib",
    "python-httpx",
    "httpx/",
    "aiohttp",
    "go-http-client",
    "java/",
    "okhttp",
    "axios",
    "node-fetch",
    "undici",
    "libwww",
    "httpclient",
    "nmap",
    "zgrab",
    "masscan",
    "nuclei",
    "sqlmap",
    "nikto",
];

const CRAWLER_TOKENS: &[&str] = &[
    "bot",
    "crawler",
    "spider",
    "slurp",
    "bingpreview",
    "facebookexternalhit",
];

const TABLET_TOKENS: &[&str] = &["ipad", "tablet", "kindle", "silk/"];
const MOBILE_TOKENS: &[&str] = &["mobile", "android", "iphone", "ipod", "windows phone"];

const EDGE_TOKENS: &[&str] = &["edg/", "edge/"];
const OPERA_TOKENS: &[&str] = &["opr/", "opera"];
const CHROME_TOKENS: &[&str] = &["chrome/", "crios"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UaInfo {
    pub device: &'static str,
    pub browser: &'static str,
    pub os: &'static str,
    pub is_bot: bool,
}

pub fn parse(ua: Option<&str>) -> UaInfo {
    let Some(lower) = ua.map(str::to_ascii_lowercase).filter(|text| !text.trim().is_empty()) else {
        // A missing UA is unknown, not proof of a bot: real browsers reach this via proxies and
        // fetch metadata requests, and probing/health checks do too. Only named tools are bots.
        return UaInfo {
            device: UNKNOWN,
            browser: UNKNOWN,
            os: UNKNOWN,
            is_bot: false,
        };
    };
    let is_bot = has(&lower, BOT_TOKENS);
    UaInfo {
        device: device(&lower, is_bot),
        browser: browser(&lower),
        os: os(&lower, is_bot),
        is_bot,
    }
}

pub fn is_login_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    has(&lower, LOGIN_PATH_MARKERS)
}

const LOGIN_PATH_MARKERS: &[&str] = &[
    "/login",
    "/signin",
    "/sign-in",
    "/auth/login",
    "/session/new",
    "/wp-login",
    "/admin/login",
    "/users/sign_in",
];

fn has(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn device(lower: &str, is_bot: bool) -> &'static str {
    if is_bot {
        "bot"
    } else if has(lower, TABLET_TOKENS) && !lower.contains("mobile") {
        "tablet"
    } else if has(lower, MOBILE_TOKENS) {
        "mobile"
    } else if lower.contains("mozilla") || browser(lower) != "other" {
        "desktop"
    } else {
        UNKNOWN
    }
}

fn browser(lower: &str) -> &'static str {
    if has(lower, CRAWLER_TOKENS) {
        "bot"
    } else if has(lower, EDGE_TOKENS) {
        "edge"
    } else if has(lower, OPERA_TOKENS) {
        "opera"
    } else if lower.contains("samsungbrowser") {
        "samsung"
    } else if has(lower, CHROME_TOKENS) {
        "chrome"
    } else if has(lower, &["firefox/", "fxios"]) {
        "firefox"
    } else if lower.contains("python") {
        "python"
    } else if lower.contains("curl/") {
        "curl"
    } else if lower.contains("wget/") {
        "wget"
    } else if lower.contains("go-http") {
        "go-http"
    } else if lower.contains("java/") {
        "java"
    } else if lower.contains("okhttp") {
        "okhttp"
    } else if lower.contains("axios") {
        "axios"
    } else if lower.contains("node-fetch") {
        "node-fetch"
    } else if lower.contains("safari/") && !lower.contains("chromium") {
        "safari"
    } else {
        "other"
    }
}

fn os(lower: &str, is_bot: bool) -> &'static str {
    if lower.contains("windows nt") {
        "windows"
    } else if lower.contains("android") {
        "android"
    } else if has(lower, &["iphone", "ipad", "ipod"]) {
        "ios"
    } else if has(lower, &["macintosh", "mac os x"]) {
        "macos"
    } else if lower.contains("linux") {
        "linux"
    } else if is_bot {
        "bot"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHROME_WINDOWS: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
    const SAFARI_IPHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.1 Mobile/15E148 Safari/604.1";
    const CHROME_ANDROID: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36";
    const IPAD: &str = "Mozilla/5.0 (iPad; CPU OS 17_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.1 Safari/604.1";

    #[test]
    fn chrome_on_windows_is_desktop() {
        let info = parse(Some(CHROME_WINDOWS));
        assert_eq!(info.device, "desktop");
        assert_eq!(info.browser, "chrome");
        assert_eq!(info.os, "windows");
        assert!(!info.is_bot);
    }

    #[test]
    fn safari_on_iphone_is_mobile() {
        let info = parse(Some(SAFARI_IPHONE));
        assert_eq!(info.device, "mobile");
        assert_eq!(info.browser, "safari");
        assert_eq!(info.os, "ios");
        assert!(!info.is_bot);
    }

    #[test]
    fn chrome_on_android_is_mobile() {
        let info = parse(Some(CHROME_ANDROID));
        assert_eq!(info.device, "mobile");
        assert_eq!(info.browser, "chrome");
        assert_eq!(info.os, "android");
    }

    #[test]
    fn ipad_is_tablet() {
        let info = parse(Some(IPAD));
        assert_eq!(info.device, "tablet");
        assert_eq!(info.browser, "safari");
        assert_eq!(info.os, "ios");
    }

    #[test]
    fn edge_and_operamask_chrome() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0";
        assert_eq!(parse(Some(edge)).browser, "edge");
        let opera = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 OPR/105.0.0.0";
        assert_eq!(parse(Some(opera)).browser, "opera");
        let samsung = "Mozilla/5.0 (Linux; Android 13; SM-X700) AppleWebKit/537.36 (KHTML, like Gecko) SamsungBrowser/20.0 Chrome/106.0.0.0 Safari/537.36";
        assert_eq!(parse(Some(samsung)).browser, "samsung");
    }

    #[test]
    fn httpx_and_scanner_are_bots() {
        assert!(parse(Some("python-httpx/0.28.1")).is_bot);
        assert!(parse(Some("TLM-Audit-Scanner/2.0")).is_bot);
        assert!(parse(Some("nuclei")).is_bot);
        assert_eq!(parse(Some("python-httpx/0.28.1")).browser, "python");
    }

    #[test]
    fn googlebot_is_bot() {
        let info = parse(Some(
            "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)",
        ));
        assert!(info.is_bot);
        assert_eq!(info.device, "bot");
        assert_eq!(info.browser, "bot");
        assert_eq!(info.os, "bot");
    }

    #[test]
    fn curl_is_bot_client() {
        let info = parse(Some("curl/8.9"));
        assert!(info.is_bot);
        assert_eq!(info.device, "bot");
        assert_eq!(info.browser, "curl");
    }

    #[test]
    fn python_requests_is_bot_client() {
        let info = parse(Some("python-requests/2.31.0"));
        assert!(info.is_bot);
        assert_eq!(info.browser, "python");
        assert_eq!(info.device, "bot");
    }

    #[test]
    fn empty_and_missing_user_agent_is_unknown_not_bot() {
        for ua in [None, Some(""), Some("   ")] {
            let info = parse(ua);
            assert_eq!(info.device, "unknown", "{ua:?}");
            assert_eq!(info.browser, "unknown", "{ua:?}");
            assert_eq!(info.os, "unknown", "{ua:?}");
            assert!(!info.is_bot, "{ua:?} must not be assumed to be a bot");
        }
    }

    #[test]
    fn unknown_human_string_is_not_a_desktop() {
        let info = parse(Some("SomethingElse/1.0"));
        assert_eq!(info.device, "unknown");
        assert_eq!(info.browser, "other");
        assert_eq!(info.os, "other");
        assert!(!info.is_bot);
    }

    #[test]
    fn login_paths_are_detected() {
        for path in [
            "/login",
            "/api/Login?next=/",
            "/signin",
            "/sign-in",
            "/auth/login",
            "/session/new",
            "/wp-login.php",
            "/admin/login",
            "/users/sign_in",
        ] {
            assert!(is_login_path(path), "{path}");
        }
        for path in ["/", "/api/overview", "/wp-content/x", "/dashboard"] {
            assert!(!is_login_path(path), "{path}");
        }
    }
}
