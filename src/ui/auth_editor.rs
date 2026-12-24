//! How a request, folder or collection proves who it is.
use super::{
    kit::*,
    rows::{key_values, RowKind},
};
use crate::models::{ApiKeyLocation, AuthConfig, AuthType, OAuthClientAuth};
use gpui_kit::{assets::IconName, prelude::*, px, AnyElement};

/// `can_authorize` offers the browser sign-in, which needs an open request to return to.
pub fn view(ui: &mut Ui, auth: Lens<AuthConfig>, can_authorize: bool) -> AnyElement {
    let Some(value) = auth.get(ui.app).cloned() else {
        return col().into_any_element();
    };
    let kind = ui.select(
        "Auth type",
        options(AuthType::all(), |kind| kind.as_str().into()),
        lens!(auth, auth_type),
    );
    let form = col().gap_3().max_w(px(560.));
    let form = match value.auth_type {
        AuthType::None => form.child(ui.hint("Sent without authentication.")),
        AuthType::Inherit => form.child(
            ui.hint("Uses the authentication of the nearest folder or collection that has one."),
        ),
        AuthType::Unsupported => form.child(ui.error(
            "The imported authentication is not supported. Choose another type before sending.",
        )),
        AuthType::BearerToken => {
            let token = ui.secret_field(
                "Token",
                "Token or {{vault:name}}",
                lens!(auth, bearer_token),
            );
            form.child(token)
                .child(ui.hint("Sent as Authorization: Bearer <token>."))
        }
        AuthType::BasicAuth | AuthType::Digest => {
            let name = ui.text_field("Username", "", lens!(auth, basic_username));
            let password = ui.secret_field(
                "Password",
                "Password or {{vault:name}}",
                lens!(auth, basic_password),
            );
            form.child(name).child(password).child(ui.hint(
                if value.auth_type == AuthType::Digest {
                    "Answers the server's challenge with MD5, SHA-256 or SHA-512-256, including sess and auth-int."
                } else {
                    "Sent as Authorization: Basic, encoded but not encrypted. Use it over HTTPS."
                },
            ))
        }
        AuthType::ApiKey => {
            let name = ui.text_field("Key name", "X-API-Key", lens!(auth, api_key_name));
            let key = ui.secret_field(
                "Key value",
                "Value or {{vault:name}}",
                lens!(auth, api_key_value),
            );
            let place = ui.select(
                "Send in",
                vec![
                    (ApiKeyLocation::Header, "Header".into()),
                    (ApiKeyLocation::QueryParam, "Query parameter".into()),
                ],
                lens!(auth, api_key_location),
            );
            form.child(name)
                .child(key)
                .child(ui.labelled("Send in", row().child(place)))
        }
        AuthType::Jwt => {
            let algorithm = ui.select(
                "Algorithm",
                options(
                    &[
                        "HS256", "HS384", "HS512", "RS256", "RS384", "RS512", "PS256", "PS384",
                        "PS512", "ES256", "ES384", "EdDSA",
                    ]
                    .map(String::from),
                    Clone::clone,
                ),
                lens!(auth, jwt.algorithm),
            );
            let key = signing_key(ui, &auth);
            let id = ui.text_field("Key ID", "Optional", lens!(auth, jwt.key_id));
            let claims = ui.code("Claims", "json", 130., lens!(auth, jwt.claims));
            form.child(ui.labelled("Algorithm", row().child(algorithm)))
                .child(key)
                .child(id)
                .child(ui.labelled("Claims, as JSON", claims))
                .child(ui.hint(
                    "Signed when the request is sent. Set exp and iat in the claims yourself.",
                ))
        }
        AuthType::AwsSigV4 => {
            let fields = [
                ui.secret_field("Access key", "", lens!(auth, aws.access_key)),
                ui.secret_field("Secret key", "", lens!(auth, aws.secret_key)),
                ui.secret_field("Session token", "Optional", lens!(auth, aws.session_token)),
                ui.text_field("Region", "us-east-1", lens!(auth, aws.region)),
                ui.text_field("Service", "s3, execute-api", lens!(auth, aws.service)),
            ];
            form.children(fields).child(ui.hint(
                "Signs exactly what is sent, so redirects to another site are not followed. Vault references work here.",
            ))
        }
        AuthType::OAuth2 => oauth(ui, &auth, form, can_authorize),
    };
    col()
        .gap_3()
        .child(ui.labelled("Auth type", row().child(kind)))
        .child(form)
        .into_any_element()
}

/// A signing key can be a PEM file of many lines, so it is masked by default and shown in
/// full only when asked for.
fn signing_key(ui: &mut Ui, auth: &Lens<AuthConfig>) -> gpui_kit::Div {
    let shown = ui.is_open("signing-key", false);
    let label = "Signing secret or private key";
    let control = if shown {
        ui.area(
            label,
            "Secret, PEM key or {{vault:name}}",
            4,
            lens!(auth, jwt.key),
        )
        .into_any_element()
    } else {
        let set = auth
            .get(ui.app)
            .is_some_and(|auth| !auth.jwt.key.is_empty());
        ui.hint(if set { "Set, hidden" } else { "Not set" })
            .into_any_element()
    };
    let toggle = ui
        .button(if shown { "Hide key" } else { "Edit key" }, |_, _, _| {})
        .icon(if shown {
            IconName::EyeOff
        } else {
            IconName::Eye
        })
        .on_click(ui.toggle("signing-key", shown));
    ui.labelled(
        label,
        col().gap_1().child(control).child(row().child(toggle)),
    )
}

fn oauth(
    ui: &mut Ui,
    auth: &Lens<AuthConfig>,
    form: gpui_kit::Div,
    can_authorize: bool,
) -> gpui_kit::Div {
    let c = lens!(auth, oauth);
    let Some(value) = c.get(ui.app).cloned() else {
        return form;
    };
    let code = value.grant == "authorization_code";
    // An empty grant is sent as client credentials, so say so.
    let shown = if code {
        "authorization_code"
    } else {
        "client_credentials"
    };
    let target = lens!(c, grant);
    let grant = ui.choose(
        "Grant",
        &shown.to_owned(),
        vec![
            ("client_credentials".to_owned(), "Client credentials".into()),
            (
                "authorization_code".to_owned(),
                "Authorization code with PKCE".into(),
            ),
        ],
        move |app, value| {
            if let Some(grant) = target.get(app) {
                *grant = value;
            }
        },
    );
    let client = ui.select(
        "Client authentication",
        vec![
            (OAuthClientAuth::Body, "Credentials in the body".into()),
            (OAuthClientAuth::Basic, "HTTP Basic".into()),
            (OAuthClientAuth::Public, "Public client, no secret".into()),
        ],
        lens!(c, client_auth),
    );
    let mut form = form.child(ui.labelled("Grant", row().child(grant)));
    if code {
        form = form.child(ui.text_field("Authorization URL", "", lens!(c, authorization_url)));
    }
    form = form
        .child(ui.text_field("Token URL", "", lens!(c, token_url)))
        .child(ui.text_field("Client ID", "", lens!(c, client_id)))
        .child(ui.labelled("Client authentication", row().child(client)));
    if value.client_auth != OAuthClientAuth::Public {
        form = form.child(ui.secret_field(
            "Client secret",
            "Secret or {{vault:name}}",
            lens!(c, client_secret),
        ));
    }
    form = form.child(ui.text_field("Scope", "", lens!(c, scope)));
    if code {
        form = form
            .child(ui.text_field(
                "Redirect URI",
                "Empty picks a free local address",
                lens!(c, redirect_uri),
            ))
            .child(ui.hint(
                "Register a loopback address with your provider. The one in use appears here once sign-in starts.",
            ));
        if can_authorize {
            form = form.child(
                row().child(ui.primary("Sign in with browser", |app, _, cx| {
                    if let Some(url) = app.authorize() {
                        cx.open_url(&url);
                    }
                })),
            );
        }
    }
    let keep = ui.check(
        "Keep tokens in the encrypted vault",
        lens!(c, persist_tokens),
    );
    form = form.child(keep);
    if value.persist_tokens {
        form = form.child(ui.hint(
            "Unlock the vault under Variables, Secrets before sending. You can review and forget tokens there.",
        ));
    }
    let more = ui.section(
        "oauth-more",
        "Refresh and provider parameters",
        false,
        |ui| {
            let refresh = ui.text_field(
                "Refresh URL",
                "Empty uses the token URL",
                lens!(c, refresh_url),
            );
            let scope = ui.text_field(
                "Refresh scope",
                "Empty uses the original scope",
                lens!(c, refresh_scope),
            );
            let mut more = col().gap_3().child(refresh).child(scope).child(ui.hint(
            "State, PKCE, grant and client fields are managed for you and cannot be replaced here.",
        ));
            for (name, title, rows) in [
                (
                    "authorization",
                    "Authorization parameters",
                    lens!(c, authorization_params),
                ),
                ("token", "Token parameters", lens!(c, token_params)),
                ("refresh", "Refresh parameters", lens!(c, refresh_params)),
            ] {
                let table = key_values(ui, name, RowKind::Plain, rows);
                more = more.child(col().gap_1().child(ui.heading(title)).child(table));
            }
            more.into_any_element()
        },
    );
    form.child(more)
}
