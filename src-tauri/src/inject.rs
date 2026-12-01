//! Initialization scripts added to the main webview.
//!
//! Only cosmetic CSS is injected. Nothing here reads or changes messages,
//! tokens or account state, and nothing defines `window.DiscordNative`, so
//! the web app stays in browser mode.

const HIDE_DOWNLOAD_PROMPTS_CSS: &str = include_str!("../../shim/hide-download-prompts.css");

/// Script that adds the "hide download prompts" stylesheet on Discord pages.
pub fn hide_download_prompts_script() -> String {
    let css = serde_json::to_string(HIDE_DOWNLOAD_PROMPTS_CSS).expect("CSS is valid UTF-8");
    format!(
        r#"(() => {{
  const host = location.hostname;
  if (host !== "discord.com" && !host.endsWith(".discord.com")) return;
  const add = () => {{
    if (document.getElementById("litecord-hide-download-prompts")) return;
    const style = document.createElement("style");
    style.id = "litecord-hide-download-prompts";
    style.textContent = {css};
    (document.head || document.documentElement).appendChild(style);
  }};
  if (document.readyState === "loading") {{
    document.addEventListener("DOMContentLoaded", add, {{ once: true }});
  }} else {{
    add();
  }}
}})();"#
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn script_embeds_css_as_a_js_string() {
        let s = super::hide_download_prompts_script();
        assert!(s.contains("guildsnav___app-download-button"));
        assert!(s.contains("litecord-hide-download-prompts"));
    }
}
