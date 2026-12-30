//! The addresses, the window's guard and the reading, without a window.

use serde_json::json;

use super::*;

fn page() -> Url {
    Sites::of(Region::Global).page
}

fn go(url: &str) -> Navigation {
    navigation(&Url::parse(url).unwrap(), &page())
}

#[test]
fn each_region_has_its_own_addresses() {
    let global = Sites::of(Region::Global);
    assert_eq!(global.page.as_str(), "https://id.snapmaker.com/?from=orca");
    assert_eq!(
        global.lookup,
        "https://id.snapmaker.com/api/common/accounts/current"
    );
    assert_eq!(global.revoke, "https://id.snapmaker.com/api/oauth2/revoke");
    let china = Sites::of(Region::China);
    assert_eq!(china.page.as_str(), "https://id.snapmaker.cn/?from=orca");
    assert_eq!(
        china.lookup,
        "https://api.snapmaker.cn/api/common/accounts/current"
    );
    for region in [Region::Global, Region::China] {
        assert_eq!(Region::of(region.id()), Some(region));
    }
}

#[test]
fn a_stand_in_is_on_this_computer_or_refused() {
    let sites = Sites::or_stand_in(Region::Global, Some("http://127.0.0.1:4711")).unwrap();
    assert_eq!(sites.page.as_str(), "http://127.0.0.1:4711/?from=orca");
    assert_eq!(sites.api, "http://127.0.0.1:4711/api");
    for elsewhere in [
        "http://example.com",
        "http://127.0.0.1.example.com:80",
        "http://127.0.0.1@example.com",
        "http://127.0.0.1:1/else",
        "nonsense",
    ] {
        assert!(Sites::or_stand_in(Region::Global, Some(elsewhere)).is_err());
    }
    let none = Sites::or_stand_in(Region::China, Some("")).unwrap();
    assert_eq!(none, Sites::of(Region::China));
}

#[test]
fn the_window_shows_the_sign_in_host_and_those_it_signs_in_through() {
    for own in [
        "https://id.snapmaker.com/?from=orca",
        "https://id.snapmaker.com/register",
        // Google's button, from the page and back to it.
        "https://api.snapmaker.com/api/oauth2/third/google?redirect=https%3A%2F%2Fid.snapmaker.com%2F",
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code",
        "https://accounts.youtube.com/accounts/SetSID?ssdc=1",
        "https://accounts.google.co.uk/accounts/SetSID",
        "https://accounts.google.de/accounts/SetSID",
        "https://id.snapmaker.com/api/oauth2/callback/google?state=a&code=b",
        "https://id.snapmaker.com/?from=orca&token=abc",
        "https://appleid.apple.com/auth/authorize",
        "https://www.facebook.com/v18.0/dialog/oauth",
        "https://github.com/login/oauth/authorize",
        // A `token` of theirs is not Snapmaker's.
        "https://accounts.google.com/signin?token=abc&_act=login_success",
        "about:blank",
    ] {
        assert_eq!(go(own), Navigation::Allow, "{own}");
    }
    for (other, host) in [
        ("http://id.snapmaker.com/", "id.snapmaker.com"),
        ("https://id.snapmaker.com:8443/", "id.snapmaker.com"),
        (
            "https://id.snapmaker.com.example.com/",
            "id.snapmaker.com.example.com",
        ),
        ("https://me@id.snapmaker.com/", "id.snapmaker.com"),
        ("https://www.snapmaker.com/", "www.snapmaker.com"),
        ("https://id.snapmaker.cn/", "id.snapmaker.cn"),
        ("https://api.snapmaker.cn/", "api.snapmaker.cn"),
        ("http://accounts.google.com/", "accounts.google.com"),
        ("https://accounts.google.com:8443/", "accounts.google.com"),
        ("https://me@github.com/", "github.com"),
        ("https://notgoogle.com/", "notgoogle.com"),
        ("https://google.com.example.com/", "google.com.example.com"),
        (
            "https://accounts.google.example.com/",
            "accounts.google.example.com",
        ),
        ("https://accounts.google.shop/", "accounts.google.shop"),
        ("file:///etc/passwd", ""),
        ("data:text/html,hello", ""),
    ] {
        assert_eq!(go(other), Navigation::Refuse(host.into()), "{other}");
    }
}

#[test]
fn the_token_is_taken_from_the_hand_over_only() {
    let token = |text: &str| Navigation::Token(text.into());
    assert_eq!(
        go("https://www.snapmaker.com/?token=a.b-c_d&_act=login_success"),
        token("a.b-c_d")
    );
    assert_eq!(
        go("https://id.snapmaker.com/?token=abc&_act=login_success"),
        token("abc")
    );
    // Sent on without the word for it.
    assert_eq!(go("https://www.snapmaker.com/?x=1&token=abc"), token("abc"));
    // "+" is itself, written out or not.
    assert_eq!(
        go("https://www.snapmaker.com/?token=a+b%2B%2F=&_act=login_success"),
        token("a+b+/=")
    );
    // Another kind of token, in a page of the host's own.
    assert_eq!(
        go("https://id.snapmaker.com/reset?token=abc"),
        Navigation::Allow
    );
    for bad in ["", "a%0D%0AX-Evil:1", "a%20b"] {
        let url = format!("https://www.snapmaker.com/?token={bad}&_act=login_success");
        assert_eq!(go(&url), Navigation::Refuse("www.snapmaker.com".into()));
    }
    assert_eq!(
        go("https://www.snapmaker.com/?token=abc&_act=logout"),
        Navigation::Refuse("www.snapmaker.com".into())
    );
    let shown = format!("{:?}", token("abc"));
    assert!(!shown.contains("abc"), "{shown}");
}

#[test]
fn who_and_which_printers_are_read() {
    let user = User::read(&json!({ "id": 42, "nickname": "Ada", "account": "a@example.com" }));
    assert_eq!(
        user,
        Some(User {
            id: "42".into(),
            name: "Ada".into()
        })
    );
    let unnamed = User::read(&json!({ "id": "7", "nickname": "", "account": "a@example.com" }));
    assert_eq!(unnamed.unwrap().name, "a@example.com");
    assert_eq!(User::read(&json!({ "nickname": "Ada" })), None);

    let entry = json!({ "deviceId": 9, "sn": "SN-1", "name": "U1", "online": 1, "ip": "10.0.0.9" });
    let printer = CloudPrinter::read(&entry).unwrap();
    assert!(printer.online);
    assert_eq!(printer.id, "9");
    assert_eq!(CloudPrinter::read(&printer.json()), Some(printer));
    for bad in [
        json!({ "deviceId": "9" }),
        json!({ "sn": "SN-1" }),
        // It would reach into other topics.
        json!({ "deviceId": "9", "sn": "+/#" }),
    ] {
        assert_eq!(CloudPrinter::read(&bad), None);
    }
    let off = json!({ "deviceId": "9", "sn": "S", "online": 0 });
    assert!(!CloudPrinter::read(&off).unwrap().online);
}
