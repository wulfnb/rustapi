use super::*;
use crate::{
    app::RustApiApp,
    models::ApiRequest,
    test_support::{Harness, Profile},
    ui::{
        files::{Kind, Selections},
        Page,
    },
};
use gpui_kit::TestAppContext;

fn open(cx: &TestAppContext) -> Harness {
    let mut collection = Collection::new("Checkout");
    for name in ["Log in", "Pay", "Log out"] {
        collection.requests.push(ApiRequest::new(name));
    }
    storage::save_collection(&collection, None).unwrap();
    let app = RustApiApp {
        page: Page::Flows,
        collections: vec![collection],
        ..Default::default()
    };
    Harness::new(cx, app)
}
fn flow(h: &Harness) -> Flow {
    h.read(|app| app.flow_editor.flow.clone())
}

#[gpui_kit::test]
fn a_flow_is_built_joined_saved_and_run(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let mut h = open(cx);
    assert!(h.sees("An empty flow"));
    assert_eq!(h.find("Run flow").disabled(), Some(true));
    h.pick("Build from a collection", "Checkout");
    let built = flow(&h);
    assert_eq!(built.nodes.len(), 3);
    assert_eq!(built.nodes[0].success.as_ref(), Some(&built.nodes[1].id));
    assert!(h.sees("Starts here"));

    h.click("Pay");
    h.pick("On success: Log out", "End the flow");
    h.pick("On failure: End the flow", "Log out");
    let pay = flow(&h).nodes[1].clone();
    assert_eq!(
        (pay.success, pay.failure),
        (None, Some(built.nodes[2].id.clone()))
    );
    h.click("Start here");
    assert_eq!(flow(&h).start, built.nodes[1].id);
    h.click("Add step");
    assert_eq!(flow(&h).nodes.len(), 4);
    h.pick("Request: Log in", "Pay");
    h.click("Delete step");
    assert_eq!(flow(&h).nodes.len(), 3);
    // Deleting the step the flow starts at, or leads to, leaves nothing dangling.
    h.click("Pay");
    h.click("Delete step");
    let left = flow(&h);
    assert_eq!(left.start, built.nodes[0].id);
    assert_eq!(left.nodes[0].success, None);

    h.fill("Flow name", "Sign in and out");
    h.fill("Most steps", "7");
    h.click("Save flow");
    assert!(h.read(|app| app.flow_editor.result.starts_with("Flow saved")));
    let file = profile
        .path()
        .join("flows")
        .join(format!("{}.json", left.id));
    let _files = Selections::new(vec![(Kind::Open, vec![file])]);
    h.pick("Build from a collection", "Checkout");
    h.click("Open flow");
    assert_eq!(
        (flow(&h).name.as_str(), flow(&h).max_steps),
        ("Sign in and out", 7)
    );
    h.click("Run flow");
    h.wait(|app| app.flow_editor.cancel.is_none());
    assert!(h.read(|app| app.flow_editor.result.contains("\"passed\": false")));
    assert!(h.has("Flow result") && h.sees("Log in"));
}

#[gpui_kit::test]
fn steps_are_dragged_within_the_canvas(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx);
    h.pick("Build from a collection", "Checkout");
    let at = |h: &Harness| flow(h).nodes[0].position;
    let before = at(&h);
    let start = h.find("Log in").bounds().center();
    h.drag("Log in", start + point(px(120.), px(200.)));
    let after = at(&h);
    let moved = [after[0] - before[0], after[1] - before[1]];
    assert!(
        (moved[0] - 120.).abs() < 4. && (moved[1] - 200.).abs() < 4.,
        "{moved:?}"
    );
    h.drag("Log in", point(px(1.), px(1.)));
    assert_eq!(at(&h), [0., 0.], "It stays on the canvas");
}

#[test]
fn arrows_leave_and_enter_on_facing_sides() {
    let (w, h) = NODE;
    let middle = [300., 300.];
    assert_eq!(
        edge_ends(middle, [300., 500.]),
        ((300. + w / 2., 300. + h), (300. + w / 2., 500.))
    );
    assert_eq!(edge_ends(middle, [300., 100.]).0 .1, 300.);
    assert_eq!(edge_ends(middle, [600., 300.]).0 .0, 300. + w);
    assert_eq!(edge_ends(middle, [0., 300.]).1 .0, w);
}
