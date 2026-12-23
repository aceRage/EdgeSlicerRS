//! Organic supports with tips or branches thinner than the lines they are
//! laid in are refused, naming the settings, as the reference refuses them
//! (Print.cpp `validate`).

use std::path::PathBuf;

use edge_config::Settings;
use edge_engine::{Chosen, Loaded, Overrides, Unwatched};

fn ledge() -> Loaded {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/tests/data/support_corpus/twopart_groups.3mf");
    edge_engine::open(&path, None).unwrap().place().unwrap()
}

/// What a slice is refused for with these settings; none where it is not.
fn refused(loaded: Loaded, set: &str) -> Option<String> {
    let mut settings = Settings::from_json(
        r#"{"enable_support": "1", "support_type": "tree(auto)", "support_style": "default",
            "support_line_width": "0.42", "tree_support_tip_diameter": "0.8",
            "tree_support_branch_diameter_organic": "2"}"#,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(loaded, &Chosen::default(), &overrides).unwrap();
    (edge_engine::slice(job, &Unwatched).err()).map(|error| error.to_string())
}

#[test]
fn a_tip_or_branch_thinner_than_its_line_is_refused() {
    let says = |set: &str, words: &[&str]| {
        let refused = refused(ledge(), set).expect(set);
        for word in words {
            assert!(refused.contains(word), "{set}: {refused}");
        }
    };
    says(
        r#"{"tree_support_tip_diameter": "0.3"}"#,
        &[
            "tree_support_tip_diameter",
            "support_line_width",
            "0.3 mm",
            "at least 0.42 mm",
        ],
    );
    // A share of the nozzle, 0.4 mm.
    says(
        r#"{"tree_support_tip_diameter": "0.5", "support_line_width": "150%"}"#,
        &["0.5 mm", "at least 0.6 mm"],
    );
    says(
        r#"{"support_line_width": "0.6", "tree_support_branch_diameter_organic": "1.1"}"#,
        &[
            "tree_support_branch_diameter_organic",
            "1.1 mm",
            "at least 1.2 mm",
        ],
    );
    says(
        r#"{"tree_support_tip_diameter": "2.5"}"#,
        &[
            "tree_support_branch_diameter_organic",
            "2.5 mm",
            "smaller tip",
        ],
    );
}

#[test]
fn what_fits_and_what_has_no_organic_branches_is_not() {
    for set in [
        r#"{"tree_support_tip_diameter": "0.42"}"#,
        r#"{"tree_support_tip_diameter": "0.3", "support_style": "tree_slim"}"#,
        r#"{"tree_support_tip_diameter": "0.3", "support_type": "normal(auto)"}"#,
        r#"{"tree_support_tip_diameter": "0.3", "enable_support": "0"}"#,
    ] {
        assert_eq!(refused(ledge(), set), None, "{set}");
    }
}

#[test]
fn an_object_with_a_tip_of_its_own_is_refused_too() {
    let mut loaded = ledge();
    loaded.own[0]
        .settings
        .push(("tree_support_tip_diameter".into(), "0.3".into()));
    let refused = refused(loaded, "{}").expect("a refusal");
    assert!(refused.contains("tips of 0.3 mm"), "{refused}");
}
