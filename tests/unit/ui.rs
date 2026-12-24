use crate::{
    app::RustApiApp,
    models::*,
    test_support::{Harness, Profile},
    ui::{
        dock::inspect_variables,
        files::{Kind, Selections},
        response_detail::{decode_response_image, response_hex},
        theme::{palette, Icons, DARK, LIGHT},
        RequestTab, ResponseTab,
    },
};
use gpui_kit::{point, px, AssetSource, TestAppContext};

/// The app with one open request.
fn open(cx: &TestAppContext, request: ApiRequest) -> Harness {
    let mut app = RustApiApp::default();
    app.tab_manager.open_tab(request, None);
    Harness::new(cx, app)
}
fn answer(h: &mut Harness, response: ApiResponse) {
    h.update(|app| app.tab_manager.active_tab_mut().unwrap().response = Some(response));
}
fn with_auth(kind: AuthType) -> ApiRequest {
    ApiRequest {
        auth: AuthConfig {
            auth_type: kind,
            ..Default::default()
        },
        ..Default::default()
    }
}

// ---- Request editor ---------------------------------------------------------------------

#[gpui_kit::test]
fn every_request_tab_and_body_type_can_be_chosen(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    for (label, tab) in [
        ("Headers", RequestTab::Headers),
        ("Auth", RequestTab::Auth),
        ("Tests", RequestTab::Tests),
        ("Scripts", RequestTab::Scripts),
        ("Settings", RequestTab::Settings),
        ("Description", RequestTab::Description),
        ("Params", RequestTab::Params),
        ("Body", RequestTab::Body),
    ] {
        h.click(label);
        assert_eq!(h.read(|app| app.request_tab), tab);
        assert_eq!(h.find(label).selected(), Some(true));
    }
    assert!(!h.modified(), "Looking around is not an edit");
    for kind in BodyType::all() {
        h.click(kind.as_str());
        assert_eq!(&h.request().body_type, kind);
    }
    h.click("JSON");
    h.fill("Request body", "{\"a\":1}");
    h.click("Format JSON");
    assert_eq!(h.request().body, "{\n  \"a\": 1\n}");
    assert!(h.modified());
}

#[gpui_kit::test]
fn the_url_and_the_parameter_table_follow_each_other(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(
        cx,
        ApiRequest {
            url: "https://example.test/list?page=1".into(),
            ..Default::default()
        },
    );
    // The table shows what the URL already had, so adding a row keeps it.
    assert_eq!(h.find("Key").value(), Some("page"));
    h.click("Add row");
    h.fill_n("Key", 1, "limit");
    h.fill_n("Value", 1, "20");
    assert_eq!(h.request().url, "https://example.test/list?page=1&limit=20");
    h.click("Use this row");
    assert_eq!(h.request().url, "https://example.test/list?limit=20");
    h.click("Use this row");
    h.click("Delete row");
    assert_eq!(h.request().query_params.len(), 1);
    h.fill("Request URL", "https://example.test/list?q=tea");
    assert_eq!(h.request().query_params[0].key, "q");
    assert_eq!(h.find("Value").value(), Some("tea"));
}

#[gpui_kit::test]
fn parameters_kept_only_in_the_table_reach_the_url(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let h = open(
        cx,
        ApiRequest {
            url: "https://example.test/list#top".into(),
            query_params: vec![KeyValue::new("page", "2")],
            ..Default::default()
        },
    );
    assert_eq!(h.request().url, "https://example.test/list?page=2#top");
    assert!(!h.modified());
}

#[gpui_kit::test]
fn the_method_menu_offers_standard_and_custom_methods(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    let mut current = "GET";
    for method in ["POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS", "GET"] {
        h.pick(&format!("Method: {current}"), method);
        assert_eq!(h.request().method.as_str(), method);
        current = method;
    }
    h.pick("Method: GET", "Custom method");
    h.fill("Custom method name", "PURGE");
    assert_eq!(h.request().method, HttpMethod::Custom("PURGE".into()));
}

#[gpui_kit::test]
fn typing_goes_where_the_cursor_is_and_can_be_undone(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.fill("Request URL", "https://example.test");
    h.key("home");
    h.type_text("x");
    h.key("backspace");
    h.key("end");
    h.type_text("/a");
    assert_eq!(h.request().url, "https://example.test/a");
    h.shortcut("a");
    h.key("backspace");
    assert_eq!(h.request().url, "");
    h.shortcut("z");
    assert_eq!(h.request().url, "https://example.test/a");
}

#[gpui_kit::test]
fn the_keyboard_alone_reaches_and_presses_controls(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.click("Params");
    h.key("tab");
    h.key("enter");
    assert_eq!(h.read(|app| app.request_tab), RequestTab::Headers);
}

#[gpui_kit::test]
fn an_imported_description_keeps_its_metadata(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(
        cx,
        ApiRequest {
            description: "Original request description".into(),
            description_metadata: Some(std::collections::BTreeMap::from([(
                "type".into(),
                serde_json::json!("text/markdown"),
            )])),
            ..Default::default()
        },
    );
    h.click("Description");
    h.fill("Request description", "Edited Markdown");
    let request = h.request();
    assert_eq!(request.description, "Edited Markdown");
    assert_eq!(
        request.description_metadata.unwrap()["type"],
        "text/markdown"
    );
}

#[gpui_kit::test]
fn bulk_editing_is_all_or_nothing_and_separate_per_request(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut request = ApiRequest::new("First");
    request.headers.push(KeyValue::new("X-Old", "original"));
    let mut h = open(cx, request);
    h.click("Headers");
    h.click("Edit as JSON");
    h.fill("Rows as JSON", "[invalid");
    h.click("Apply rows");
    assert_eq!(h.request().headers[0].value, "original");
    h.update(|app| app.tab_manager.open_tab(ApiRequest::new("Second"), None));
    h.click("Edit as JSON");
    let rows = vec![KeyValue {
        description: "kept".into(),
        enabled: false,
        ..KeyValue::new("X-New", "updated")
    }];
    h.fill("Rows as JSON", &serde_json::to_string(&rows).unwrap());
    h.click("Apply rows");
    let row = h.request().headers[0].clone();
    assert_eq!(
        (row.key.as_str(), row.enabled, row.description.as_str()),
        ("X-New", false, "kept")
    );
    h.click("First");
    assert_eq!(h.find("Rows as JSON").value(), Some("[invalid"));
    h.click("Reload from table");
    assert!(h.find("Rows as JSON").value().unwrap().contains("X-Old"));
}

#[gpui_kit::test]
fn header_names_are_suggested_and_presets_are_kept(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.click("Headers");
    h.click("Add row");
    h.fill("Key", "content-t");
    h.click("Content-Type");
    h.fill("Value", "application/json");
    h.click("Row description");
    // The first control of this name is the request's own tab.
    h.fill_n("Description", 1, "Retained metadata");
    let kept = h.request().headers;
    assert_eq!(kept[0].key, "Content-Type");
    h.click("Header presets");
    h.fill("Preset name", "JSON headers");
    h.click("Save headers as preset");
    let presets = || {
        crate::storage::HeaderPresets::load(profile.path())
            .unwrap()
            .presets
            .len()
    };
    assert_eq!(presets(), 1);
    h.click("Delete row");
    h.click("Replace all");
    assert_eq!(h.request().headers.len(), 1);
    h.click("Append");
    assert_eq!(h.request().headers.len(), 2);
    h.click("Delete preset");
    assert_eq!(presets(), 0);
}

#[gpui_kit::test]
fn checks_and_extractions_are_added_edited_and_removed(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.click("Tests");
    h.click("Add check");
    h.pick("Check: Status is", "Matches JSON Schema");
    h.fill("Expected", "{\n  \"type\": \"object\"\n}");
    let check = h.request().checks[0].clone();
    assert_eq!(check.kind, AssertionKind::JsonSchema);
    assert!(check.expected.contains("object"));
    h.click("Add extraction");
    h.fill("Variable", "token");
    h.fill("JSON Pointer", "/token");
    assert_eq!(h.request().extractors[0].pointer, "/token");
    h.click("Remove check");
    h.click("Remove extraction");
    assert!(h.request().checks.is_empty() && h.request().extractors.is_empty());
}

#[gpui_kit::test]
fn settings_accept_numbers_in_range_only(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.click("Settings");
    h.fill("Timeout (ms)", "1500");
    assert_eq!(h.request().settings.timeout_ms, 1500);
    h.fill("Timeout (ms)", "soon");
    h.click("Proxy URL");
    // Leaving the field brings back the number in use.
    assert_eq!(h.find("Timeout (ms)").value(), Some("1500"));
    h.click("Verify TLS certificates");
    assert!(!h.request().settings.verify_tls);
    assert!(h.sees("TLS certificate checks are off for this request"));
}

#[gpui_kit::test]
fn uploads_take_files_and_split_several_into_parts(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let files: Vec<_> = ["a.txt", "b.txt"].map(|f| profile.path().join(f)).into();
    let _files = Selections::new(vec![
        (Kind::Files, files.clone()),
        (Kind::Open, vec![files[0].clone()]),
    ]);
    let mut h = open(cx, ApiRequest::default());
    h.click("Body");
    h.click("Form Data");
    h.click("Add row");
    h.fill("Key", "upload");
    h.click("upload is a file");
    h.click("Choose files");
    let form = h.request().form_data;
    assert_eq!(form.len(), 2);
    assert!(form.iter().all(|row| row.file && row.key == "upload"));
    assert_eq!(form[1].value, files[1].to_string_lossy());
    h.click("Binary");
    h.click("Choose file");
    assert_eq!(h.request().binary_file, files[0].to_string_lossy());
    assert!(h.modified());
}

#[gpui_kit::test]
fn a_graphql_body_is_edited_formatted_and_explored(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    h.click("Body");
    h.click("GraphQL");
    h.fill("Query or mutation", "query Q{me{id}}");
    h.click("Format GraphQL");
    assert!(h.request().graphql.unwrap().query.contains("me {"));
    h.fill("Operation name", "Q");
    assert_eq!(h.request().graphql.unwrap().operation_name, "Q");
    h.click("Use introspection query");
    assert!(h.request().graphql.unwrap().query.contains("__schema"));
}

#[gpui_kit::test]
fn a_variable_is_inserted_into_the_url(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(
        cx,
        ApiRequest {
            url: "https://".into(),
            ..Default::default()
        },
    );
    h.update(|app| {
        app.global_variables
            .variables
            .insert("host".into(), "example.test".into());
    });
    h.click("Insert a variable into the URL");
    h.click("{{host}}");
    h.click("{{$uuid}}");
    assert_eq!(h.request().url, "https://{{host}}{{$uuid}}");
}

// ---- Authentication ---------------------------------------------------------------------

#[gpui_kit::test]
fn every_auth_type_shows_its_own_fields(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, with_auth(AuthType::None));
    h.click("Auth");
    let mut current = AuthType::None;
    for (kind, field) in [
        (AuthType::BearerToken, "Token"),
        (AuthType::BasicAuth, "Password"),
        (AuthType::ApiKey, "Key name"),
        (AuthType::OAuth2, "Token URL"),
        (AuthType::Jwt, "Claims"),
        (AuthType::AwsSigV4, "Region"),
        (AuthType::Digest, "Username"),
    ] {
        h.pick(&format!("Auth type: {}", current.as_str()), kind.as_str());
        assert_eq!(h.request().auth.auth_type, kind);
        assert!(h.has(field), "{} has no {field}", kind.as_str());
        current = kind;
    }
    h.fill("Username", "ada");
    assert_eq!(h.request().auth.basic_username, "ada");
    h.pick("Auth type: Digest", AuthType::Inherit.as_str());
    assert!(h.sees("nearest folder or collection"));
    h.update(|app| {
        let tab = app.tab_manager.active_tab_mut().unwrap();
        tab.request.auth.auth_type = AuthType::Unsupported;
    });
    assert!(h.sees("Choose another type before sending"));
}

#[gpui_kit::test]
fn credentials_are_masked_until_asked_for(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, with_auth(AuthType::BearerToken));
    h.click("Auth");
    h.fill("Token", "private-token");
    assert_eq!(h.request().auth.bearer_token, "private-token");
    assert!(!h.text().iter().any(|text| text.contains("private-token")));
    h.pick("Auth type: Bearer Token", AuthType::Jwt.as_str());
    assert!(h.sees("Not set"));
    h.click("Edit key");
    h.fill("Signing secret or private key", "signing-secret");
    h.click("Hide key");
    assert_eq!(h.request().auth.jwt.key, "signing-secret");
    assert!(h.sees("Set, hidden") && !h.sees("signing-secret"));
    h.pick("Algorithm: HS256", "HS512");
    assert_eq!(h.request().auth.jwt.algorithm, "HS512");
}

#[gpui_kit::test]
fn an_api_key_can_go_into_the_query(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, with_auth(AuthType::ApiKey));
    h.click("Auth");
    h.pick("Send in: Header", "Query parameter");
    assert_eq!(
        h.request().auth.api_key_location,
        ApiKeyLocation::QueryParam
    );
    h.pick("Send in: Query parameter", "Header");
    assert_eq!(h.request().auth.api_key_location, ApiKeyLocation::Header);
}

#[gpui_kit::test]
fn oauth_options_change_the_form_and_start_a_sign_in(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, with_auth(AuthType::OAuth2));
    h.click("Auth");
    assert!(h.has("Client secret") && !h.has("Sign in with browser"));
    h.pick(
        "Client authentication: Credentials in the body",
        "HTTP Basic",
    );
    assert_eq!(h.request().auth.oauth.client_auth, OAuthClientAuth::Basic);
    h.pick(
        "Client authentication: HTTP Basic",
        "Public client, no secret",
    );
    assert_eq!(h.request().auth.oauth.client_auth, OAuthClientAuth::Public);
    assert!(!h.has("Client secret"));
    h.pick("Grant: Client credentials", "Authorization code with PKCE");
    h.click("Keep tokens in the encrypted vault");
    assert!(h.request().auth.oauth.persist_tokens);
    h.click("Refresh and provider parameters");
    h.fill("Refresh URL", "https://id.test/refresh");
    assert_eq!(
        h.request().auth.oauth.refresh_url,
        "https://id.test/refresh"
    );
    h.fill("Authorization URL", "https://id.test/authorize");
    h.fill("Token URL", "https://id.test/token");
    h.fill("Client ID", "desktop");
    h.click("Sign in with browser");
    let url = h.cx.opened_url().expect("the browser opens");
    assert!(url.starts_with("https://id.test/authorize?") && url.contains("code_challenge"));
}

// ---- Responses --------------------------------------------------------------------------

fn json_response() -> ApiResponse {
    ApiResponse {
        status: 200,
        status_text: "OK".into(),
        body: "{\"user\":{\"name\":\"Example\"}}".into(),
        headers: vec![("content-type".into(), "application/json".into())],
        time_ms: 35,
        headers_time_ms: 10,
        size: 27,
        ..Default::default()
    }
}

#[gpui_kit::test]
fn every_response_tab_shows_its_part(cx: &mut TestAppContext) {
    let profile = Profile::new();
    let saved = profile.path().join("body.json");
    let _files = Selections::new(vec![(Kind::Save, vec![saved.clone()])]);
    let mut h = open(cx, ApiRequest::default());
    assert!(h.sees("No response yet"));
    answer(&mut h, json_response());
    assert!(h.sees("200 OK") && h.sees("35 ms") && h.sees("27 B"));
    let shown = |h: &mut Harness| {
        let found = h.find("Response body");
        found.value().unwrap_or_default().to_owned()
    };
    assert!(shown(&mut h).contains("\"name\": \"Example\""));
    h.click("Format JSON");
    assert_eq!(shown(&mut h), json_response().body);
    h.click("Copy response");
    assert_eq!(h.copied(), json_response().body);
    h.click("Download response");
    assert_eq!(
        std::fs::read_to_string(saved).unwrap(),
        json_response().body
    );
    h.fill("Search response", "Example");
    assert!(h.sees("1 match"));
    h.fill("Search response", "");

    h.click("JSON tree");
    assert_eq!(h.read(|app| app.response_tab), ResponseTab::Tree);
    assert!(!h.sees("Example"));
    h.click("user {1 field}");
    assert!(h.sees("Example"));
    h.fill("JSON Pointer", "/user/missing");
    assert!(h.sees("No value at this JSON Pointer"));
    h.fill("JSON Pointer", "/user/name");
    assert!(h.sees("Example"));

    h.click("Raw");
    assert!(h.find("Bytes").value().unwrap().starts_with("00000000"));
    h.click("Timing");
    assert!(h.sees("Body transfer") && h.sees("25 ms"));
    h.click("Preview");
    assert!(h.has("$ {1 field}"));
    // The request has a tab of the same name further up.
    h.click_n("Headers", 1);
    assert_eq!(h.read(|app| app.response_tab), ResponseTab::Headers);
    assert!(h.sees("content-type") && h.sees("application/json"));
}

#[gpui_kit::test]
fn checks_errors_and_skips_are_told_apart(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    answer(&mut h, ApiResponse::error("Network unavailable"));
    assert!(h.sees("Failed") && h.sees("Network unavailable"));
    answer(
        &mut h,
        ApiResponse {
            skipped: true,
            ..Default::default()
        },
    );
    assert!(h.sees("The request was not sent"));
    let result = |name: &str, passed| TestResult {
        name: name.into(),
        passed,
        message: String::new(),
    };
    answer(
        &mut h,
        ApiResponse {
            tests: vec![result("is quick", true), result("is right", false)],
            ..json_response()
        },
    );
    assert!(h.sees("Checks: 1 of 2 passed"));
    assert!(h.sees("Failed: is right"), "Failures open by themselves");
}

#[gpui_kit::test]
fn previews_never_run_markup_and_limit_their_input(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut png = std::io::Cursor::new(vec![]);
    image::RgbaImage::new(2, 3)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let response = |mime: &str, body: &str, raw: Vec<u8>| ApiResponse {
        status: 200,
        headers: vec![("CONTENT-TYPE".into(), mime.into())],
        body: body.into(),
        raw_body: raw,
        ..Default::default()
    };
    let mut h = open(cx, ApiRequest::default());
    answer(&mut h, response("image/png", "", png.into_inner()));
    h.click("Preview");
    assert!(h.sees("2 × 3 pixels"));
    for (raw, body) in [(vec![], "not an image"), (vec![0; 8 * 1024 * 1024 + 1], "")] {
        answer(&mut h, response("image/png", body, raw));
        assert!(h.sees("Download the response to open it elsewhere"));
    }
    // JSON is recognised from the body even when the server labels it as text.
    answer(&mut h, response("text/plain", r#" [{"a":1},2]"#, vec![]));
    assert!(h.has("$ [2 items]"));
    answer(&mut h, response("application/json", "{broken", vec![]));
    assert!(h.sees("This is not complete, valid JSON"));
    answer(&mut h, response("text/html", "<b>x</b>", vec![]));
    assert!(h.sees("Nothing in it runs"));
    let long = "<b>x</b>\n".repeat(10_000);
    answer(&mut h, response("application/xml", &long, vec![]));
    assert!(h.sees("limited to 64 KiB"));
}

#[test]
fn image_decoding_preserves_pixels_and_enforces_limits() {
    let encode = |image: image::RgbaImage| {
        let mut bytes = std::io::Cursor::new(vec![]);
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    };
    let red = image::Rgba([255, 0, 0, 255]);
    let image = decode_response_image(&encode(image::RgbaImage::from_pixel(1, 1, red))).unwrap();
    assert_eq!(image.dimensions(), (1, 1));
    assert_eq!(*image.get_pixel(0, 0), red);
    assert!(decode_response_image(b"<html><script>bad()</script></html>").is_err());
    assert!(decode_response_image(&vec![0; 8 * 1024 * 1024 + 1]).is_err());
    assert!(decode_response_image(&encode(image::RgbaImage::new(4097, 1))).is_err());
    assert_eq!(response_hex(&[0, 255, 128]), "00000000  00 ff 80");
}

#[gpui_kit::test]
fn examples_are_redacted_duplicated_edited_and_deleted(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut request = ApiRequest::new("Create");
    request.url = "https://example.test/items".into();
    request
        .headers
        .push(KeyValue::new("Authorization", "private-token"));
    let mut h = open(cx, request);
    answer(
        &mut h,
        ApiResponse {
            status: 201,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: r#"{"id":1}"#.into(),
            ..Default::default()
        },
    );
    h.click("Saved examples (0)");
    h.click("Save response as example");
    let examples = h.request().examples;
    assert_eq!(examples.len(), 1);
    assert!(!serde_json::to_string(&examples)
        .unwrap()
        .contains("private-token"));
    assert_eq!(examples[0].response.status, 201);
    h.click("Create 201");
    h.click("Add response header");
    assert_eq!(h.request().examples[0].response.headers.len(), 2);
    h.click_n("Remove header", 1);
    assert_eq!(h.request().examples[0].response.headers.len(), 1);
    h.click("Duplicate example");
    let examples = h.request().examples;
    assert_eq!(examples[1].name, "Create 201 (copy)");
    assert_ne!(examples[0].id, examples[1].id);
    h.click("Delete example");
    assert_eq!(h.request().examples[0].name, "Create 201 (copy)");
    h.click("Create 201 (copy)");
    h.click("Try");
    h.read(|app| {
        assert_eq!(app.tab_manager.tabs.len(), 2);
        let tried = &app.tab_manager.active_tab().unwrap().request;
        assert_eq!(tried.url, "https://example.test/items");
    });
    // A failed response cannot become an example.
    answer(&mut h, ApiResponse::error("Connection refused"));
    let count = h.request().examples.len();
    h.click(&format!("Saved examples ({count})"));
    h.click("Save response as example");
    assert_eq!(h.request().examples.len(), count);
}

// ---- Look -------------------------------------------------------------------------------

/// Contrast between two colours, from 1 (none) to 21, as WCAG defines it.
fn contrast(a: u32, b: u32) -> f64 {
    let light = |colour: u32| {
        let part = |shift: u32| {
            let c = f64::from((colour >> shift) & 0xff) / 255.;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(16) + 0.7152 * part(8) + 0.0722 * part(0)
    };
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn text_is_readable_on_every_surface_of_both_themes() {
    for (theme, p) in [("dark", DARK), ("light", LIGHT)] {
        let inks = [
            ("ink", p.ink),
            ("dim", p.dim),
            ("ok", p.ok),
            ("info", p.info),
            ("warn", p.warn),
            ("danger", p.danger),
            ("patch", p.patch),
            ("head", p.head),
            ("options", p.options),
            ("custom", p.custom),
        ];
        for (surface, background) in [
            ("canvas", p.canvas),
            ("panel", p.panel),
            ("raised", p.raised),
            ("selected", p.selected),
        ] {
            for (name, ink) in inks {
                let ratio = contrast(ink, background);
                assert!(ratio >= 4.5, "{theme}: {name} on {surface} is {ratio:.2}");
            }
        }
        assert!(contrast(p.on_ember, p.ember) >= 4.5, "{theme}: main button");
        assert!(contrast(p.ink, p.danger_surface) >= 4.5, "{theme}: error");
        assert!(contrast(p.ember, p.canvas) >= 3., "{theme}: tab underline");
    }
}

#[gpui_kit::test]
fn the_theme_menu_switches_the_whole_window(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = Harness::new(cx, RustApiApp::default());
    for (name, expected) in [("Light", LIGHT.canvas), ("Dark", DARK.canvas)] {
        h.pick("Theme", name);
        let shown = h.on_window(|_, cx| {
            use gpui_kit::component::ActiveTheme;
            (palette(cx).canvas, cx.theme().background)
        });
        assert_eq!(shown.0, expected);
        assert_eq!(shown.1, crate::ui::theme::colour(expected), "{name}");
    }
}

#[test]
fn every_icon_named_in_the_source_is_bundled() {
    let mut names = std::collections::BTreeSet::new();
    for file in std::fs::read_dir("src/ui").unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        for part in text.split("IconName::").skip(1) {
            let name: String = part.chars().take_while(|c| c.is_alphanumeric()).collect();
            if name.starts_with(char::is_uppercase) {
                names.insert(name);
            }
        }
    }
    assert!(names.contains("Send") && names.len() > 25);
    for name in names {
        let mut path = String::new();
        for (index, c) in name.chars().enumerate() {
            if c.is_uppercase() && index > 0 {
                path.push('-');
            }
            path.extend(c.to_lowercase());
        }
        let path = format!("icons/{path}.svg");
        assert!(
            matches!(Icons.load(&path), Ok(Some(_))),
            "{path} is not bundled"
        );
    }
}

#[gpui_kit::test]
fn the_panels_can_be_resized(cx: &mut TestAppContext) {
    let _profile = Profile::new();
    let mut h = open(cx, ApiRequest::default());
    let before = h.find("Search requests").bounds().size.width;
    let edge = point(px(357.), px(700.));
    h.on_window(|window, cx| {
        use gpui_kit::{test::TestEventExt, MouseButton};
        window.pointer_move(edge, None, cx);
        window.pointer_down(edge, MouseButton::Left, cx);
        for x in [380., 420., 457.] {
            window.pointer_move(point(px(x), edge.y), Some(MouseButton::Left), cx);
        }
        window.pointer_up(point(px(457.), edge.y), MouseButton::Left, cx);
    });
    h.refresh();
    let after = h.find("Search requests").bounds().size.width;
    assert!(
        after > before + px(60.),
        "{before:?} did not grow: {after:?}"
    );
}

// ---- Logic behind the views -------------------------------------------------------------

#[test]
fn the_inspector_masks_whatever_leads_to_a_secret() {
    let mut vars = rustapi::variables::Variables::default();
    vars.environment
        .insert("credential".into(), "private-value".into());
    vars.local
        .insert("alias".into(), "prefix {{ credential }}".into());
    vars.local.insert("broken".into(), "{{missing}}".into());
    let env = Environment {
        variables: vec![KeyValue {
            value_type: "secret".into(),
            ..KeyValue::new("credential", "private-value")
        }],
        ..Default::default()
    };
    let masked = inspect_variables(&vars, Default::default(), Some(&env), false);
    for item in &masked {
        assert!(!item.raw.contains("private-value"));
        assert!(!format!("{:?}", item.resolved).contains("private-value"));
    }
    let broken = masked.iter().find(|item| item.name == "broken").unwrap();
    let error = broken.resolved.as_ref().unwrap_err();
    assert!(error.contains("Unresolved variable: missing"));
    let shown = inspect_variables(&vars, Default::default(), Some(&env), true);
    let alias = shown.iter().find(|item| item.name == "alias").unwrap();
    assert_eq!(alias.resolved.as_deref(), Ok("prefix private-value"));
}

#[test]
fn header_and_variable_suggestions_match_prefix_scope_and_references() {
    use super::autocomplete::*;
    assert_eq!(suggest_headers("  ").len(), 8);
    assert_eq!(suggest_headers(" content-t"), ["Content-Type"]);
    assert!(suggest_headers("missing").is_empty());
    let one = |name: &str| [(name.to_string(), "value".to_string())].into();
    let vars = rustapi::variables::Variables {
        global: one("api_global"),
        collection: one("api_collection"),
        environment: one("api_environment"),
        local_overrides: one("api_override"),
        data: one("api_data"),
        local: one("api_local"),
        secrets: one("api_secret"),
    };
    let found: Vec<_> = suggest_variables("{{API_", &vars);
    assert_eq!(
        found
            .iter()
            .map(|(name, scope)| (name.as_str(), *scope))
            .collect::<Vec<_>>(),
        [
            ("vault:api_secret", "Vault"),
            ("api_local", "Local"),
            ("api_data", "Iteration"),
            ("api_override", "Environment (local override)"),
            ("api_environment", "Environment"),
            ("api_collection", "Collection/Folder"),
            ("api_global", "Global"),
        ]
    );
    assert_eq!(
        suggest_variables("$rand", &vars).len(),
        DYNAMIC_VARIABLES
            .iter()
            .filter(|v| v.starts_with("$random"))
            .count()
    );
    assert_eq!(
        suggest_variables("", &vars).len(),
        7 + DYNAMIC_VARIABLES.len()
    );
    assert_eq!(
        extract_variables("{{a}}/{{ b }}?x={{a}}&y={{}}&z={{open"),
        ["a", "b"]
    );
    assert!(extract_variables("plain } text").is_empty());
}
