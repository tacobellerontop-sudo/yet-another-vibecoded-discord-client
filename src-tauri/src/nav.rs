//! Decides which URLs stay inside the Litecord window and which are handed
//! to the system browser.
//!
//! Kept free of Tauri types so it can be unit tested on any CI runner.

use url::Url;

/// Hosts (and all their subdomains) that may be shown as the top-level page
/// or in a popup window inside the app.
///
/// Keep this list short. Anything not listed here opens in the system browser
/// when the user clicks it.
pub const IN_APP_HOSTS: &[&str] = &[
    // Discord itself.
    "discord.com",
    "discordapp.com",
    "discord.gg",
    // Captcha providers used by the login / registration flow.
    "hcaptcha.com",
    "challenges.cloudflare.com",
];

/// What to do with a URL the web app tries to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Load it inside the app.
    InApp,
    /// Hand it to the operating system (default browser / mail client).
    External,
    /// Drop it silently.
    Block,
}

fn host_matches(host: &str, allowed: &str) -> bool {
    host == allowed
        || (host.len() > allowed.len()
            && host.ends_with(allowed)
            && host.as_bytes()[host.len() - allowed.len() - 1] == b'.')
}

/// `true` if the URL is https and its host is on [`IN_APP_HOSTS`].
pub fn is_in_app(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .map(|h| IN_APP_HOSTS.iter().any(|a| host_matches(h, a)))
            .unwrap_or(false)
}

/// Schemes that the page uses internally and that never leave the webview.
fn is_internal_scheme(url: &Url) -> bool {
    matches!(url.scheme(), "about" | "blob" | "data")
}

/// Decision for a **top-level / popup** navigation (a `window.open`, a
/// `target=_blank` link, or a main-frame navigation).
pub fn decide_top_level(url: &Url) -> Decision {
    if is_in_app(url) {
        return Decision::InApp;
    }
    match url.scheme() {
        // Normal web links and mail links go to the OS.
        "http" | "https" | "mailto" => Decision::External,
        // about:, blob:, data: popups and custom schemes (steam://, spotify:,
        // file:, …) are dropped. Custom schemes could launch arbitrary local
        // programs, so we never pass them on.
        _ => Decision::Block,
    }
}

/// Decision for a navigation that may belong to **any frame** (including
/// iframes such as hCaptcha, YouTube or Spotify embeds).
///
/// On macOS and Linux the webview's navigation callback fires for subframes
/// as well, so we cannot block unknown hosts here without breaking embeds.
/// Unknown hosts are allowed; main-frame navigations away from Discord are
/// caught separately via the page-load callback (see `main.rs`).
pub fn decide_any_frame(url: &Url) -> bool {
    match url.scheme() {
        "http" | "https" => true,
        _ if is_internal_scheme(url) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> Url {
        s.parse().unwrap()
    }

    #[test]
    fn discord_stays_in_app() {
        for s in [
            "https://discord.com/app",
            "https://discord.com/channels/@me",
            "https://canary.discord.com/app",
            "https://discordapp.com/login",
            "https://discord.gg/abc",
            "https://newassets.hcaptcha.com/captcha/v1/x",
            "https://challenges.cloudflare.com/cdn-cgi/x",
        ] {
            assert_eq!(decide_top_level(&u(s)), Decision::InApp, "{s}");
        }
    }

    #[test]
    fn lookalike_hosts_go_external() {
        for s in [
            "https://evildiscord.com/",
            "https://discord.com.evil.example/",
            "https://example.com/?u=discord.com",
            "http://discord.com/app", // plain http is not trusted in-app
        ] {
            assert_eq!(decide_top_level(&u(s)), Decision::External, "{s}");
        }
    }

    #[test]
    fn other_links_go_external() {
        assert_eq!(
            decide_top_level(&u("https://github.com/")),
            Decision::External
        );
        assert_eq!(
            decide_top_level(&u("https://cdn.discordapp.net/x.png")),
            Decision::External
        );
        assert_eq!(
            decide_top_level(&u("mailto:a@example.com")),
            Decision::External
        );
    }

    #[test]
    fn custom_schemes_are_blocked() {
        assert_eq!(decide_top_level(&u("steam://run/1")), Decision::Block);
        assert_eq!(decide_top_level(&u("file:///etc/passwd")), Decision::Block);
        assert!(!decide_any_frame(&u("file:///etc/passwd")));
        assert!(!decide_any_frame(&u("steam://run/1")));
        assert_eq!(decide_top_level(&u("about:blank")), Decision::Block);
    }

    #[test]
    fn frames_may_load_embeds() {
        assert!(decide_any_frame(&u("https://www.youtube.com/embed/x")));
        assert!(decide_any_frame(&u("about:blank")));
        assert!(decide_any_frame(&u("blob:https://discord.com/1234")));
    }
}
