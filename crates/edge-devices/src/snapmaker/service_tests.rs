//! How an answer of the service is read. What it is asked is tested with
//! the session (`api/snapmaker_account_tests.rs`).

use super::*;

#[test]
fn the_code_counts_not_the_status() {
    let of = |status, body: Value| read(status, &body.to_string());
    assert_eq!(of(200, json!({ "code": 200, "data": [1] })), Ok(json!([1])));
    assert_eq!(of(200, json!({ "code": 0, "data": 2 })), Ok(json!(2)));
    for (status, body) in [
        (
            200,
            json!({ "code": 110002, "msg": "Missing authorization" }),
        ),
        (200, json!({ "code": 100110 })),
        (200, json!({ "code": 401 })),
        (401, json!({})),
        (403, json!({ "code": 5 })),
    ] {
        assert_eq!(of(status, body.clone()), Err(Trouble::Ended), "{body}");
    }
    assert_eq!(
        of(200, json!({ "code": 602000, "msg": "No\r\nsuch" })),
        Err(Trouble::Said(
            "Snapmaker's service refused (602000): Nosuch".into()
        ))
    );
    let over = of(200, json!({ "code": 601005 }));
    assert_eq!(over, Err(Trouble::Certificate));
    assert_eq!(
        read(502, "<html>"),
        Err(Trouble::Said("Snapmaker's service refused (502).".into()))
    );
    assert!(read(200, "<html>").is_err());
}

#[test]
fn a_token_is_taken_out_of_what_is_said() {
    let said = clean(Trouble::Said("no T0KEN here".into()), "T0KEN");
    assert_eq!(said, Trouble::Said("no *** here".into()));
}
