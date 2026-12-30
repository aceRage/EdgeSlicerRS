//! Which addresses may be handed to the system's browser.

/// A web page for the system's browser: a plain `https` address, as it is
/// written out; None for any other, which is not opened.
pub fn web_page(address: &str) -> Option<String> {
    let url = url::Url::parse(address).ok()?;
    let plain = url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none();
    let written = url.to_string();
    let clean = !written.chars().any(|c| c.is_whitespace() || c.is_control());
    (plain && clean && written.len() <= 16 * 1024).then_some(written)
}
