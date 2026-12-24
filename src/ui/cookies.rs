//! The workspace's cookies, and their exchange with a browser.
use super::kit::*;
use crate::{
    app::{Confirm, Removal},
    storage,
};
use gpui_kit::{
    assets::IconName, component::label::Label, div, prelude::*, px, AnyElement, ClipboardItem,
};

pub fn page(ui: &mut Ui) -> AnyElement {
    let jar = ui.app.service.clone();
    let persistent = jar.cookies.persistent();
    let entries = jar.cookies.entries();
    let mut list = col().gap_2();
    if entries.is_empty() {
        list = list.child(
            ui.hint("No cookies yet. They arrive with responses, or you can add one below."),
        );
    }
    for cookie in &entries {
        let line = ui.scoped(
            format!("{}{}{}", cookie.domain, cookie.path, cookie.name),
            |ui| {
                let mut facts = vec![format!("{}{}", cookie.domain, cookie.path)];
                if cookie.secure {
                    facts.push("Secure".into());
                }
                if cookie.http_only {
                    facts.push("HttpOnly".into());
                }
                if !cookie.same_site.is_empty() {
                    facts.push(format!("SameSite {}", cookie.same_site));
                }
                let (edit, gone) = (cookie.clone(), cookie.clone());
                row()
                    .gap_3()
                    .child(Label::new(cookie.name.clone()).w(px(200.)).truncate())
                    .child(ui.hint(facts.join(", ")).flex_1())
                    .child(ui.button("Edit", move |app, _, _| {
                        app.cookie_url = format!(
                            "{}://{}{}",
                            if edit.secure { "https" } else { "http" },
                            edit.domain.trim_start_matches('.'),
                            edit.path
                        );
                        app.cookie_value = set_cookie_value(&edit);
                    }))
                    .child(ui.button("Delete", move |app, _, _| {
                        let removed =
                            app.service
                                .cookies
                                .remove(&gone.domain, &gone.path, &gone.name);
                        app.result(removed);
                    }))
            },
        );
        list = list.child(line);
    }
    let url = ui.text_field("Site URL", "https://example.com/", lens!(cookie_url));
    let value = ui.secret_field(
        "Set-Cookie value",
        "session=…; Path=/; Secure",
        lens!(cookie_value),
    );
    let mut content = col()
        .max_w(px(820.))
        .child(
            row()
                .justify_between()
                .child(ui.heading("Cookies"))
                .child(enabled(
                    ui.button("Clear all cookies", |app, _, _| {
                        app.confirm = Some(Confirm {
                            title: "Clear all cookies?".into(),
                            message: "Requests will be sent without them until new ones arrive."
                                .into(),
                            button: "Clear all cookies",
                            removal: Removal::Cookies,
                        });
                    }),
                    !entries.is_empty(),
                )),
        )
        .child(ui.hint(if persistent {
            "Kept encrypted in this workspace while the vault is unlocked."
        } else {
            "Kept in memory until you quit."
        }))
        .children(jar.cookies.last_error().map(|error| ui.error(error)));
    if !persistent {
        content = content.child(row().child(ui.button(
            "Keep cookies in the encrypted vault",
            |app, _, _| {
                if app.vault_unlocked {
                    let path = storage::get_app_data_dir().join(".local/cookies.json");
                    let kept = app.service.cookies.unlock(&path, &app.vault_password);
                    app.result(kept);
                } else {
                    app.error =
                        Some("Unlock the vault first, under Variables and then Secrets.".into());
                }
            },
        )));
    }
    content = content
        .child(list)
        .child(div().pt_3().child(ui.heading("Add or replace a cookie")))
        .child(url)
        .child(value)
        .child(ui.hint("Max-Age=0 removes a cookie."))
        .child(row().child(ui.button("Set cookie", |app, _, _| {
            let set = app.service.cookies.set(&app.cookie_url, &app.cookie_value);
            app.result(set);
        })))
        .child(div().pt_3().child(ui.heading("Bring cookies from a browser")))
        .child(ui.hint(
            "Export the connector, load it in Chromium as an unpacked extension, then connect. Cookies are merged when you ask for it; deleting one here does not delete it in the browser.",
        ))
        .child(
            row()
                .gap_2()
                .child(ui.button("Export browser connector", |app, window, cx| {
                    super::files::folder("Choose where to put the connector").then(
                        app,
                        window,
                        cx,
                        |app, parent, _, cx| {
                            let exported = rustapi::http::export_connector(&parent);
                            if let Some(path) = app.result(exported) {
                                let path = path.display().to_string();
                                app.notice = format!("Connector exported and its path copied: {path}");
                                cx.write_to_clipboard(ClipboardItem::new_string(path));
                            }
                        },
                    );
                }))
                .child(
                    ui.button("Setup guide", |_, _, cx| {
                        cx.open_url(
                            "https://github.com/wulfnb/rustapi/tree/main/browser-connector",
                        );
                    })
                    .icon(IconName::ExternalLink),
                ),
        );
    content = match &ui.app.cookie_bridge {
        None => content.child(
            row().child(ui.button("Enable browser connection", |app, _, _| {
                let started = rustapi::http::CookieBridge::start(app.service.cookies.clone());
                app.cookie_bridge = app.result(started);
            })),
        ),
        Some(bridge) => {
            let pairing = bridge.pairing.clone();
            content
                .child(Label::new(format!("Waiting on {}", bridge.server.address)))
                .child(
                    row()
                        .gap_2()
                        .child(ui.primary("Copy private pairing URL", move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(pairing.clone()));
                        }))
                        .child(ui.button("Disable browser connection", |app, _, _| {
                            app.cookie_bridge = None;
                        })),
                )
        }
    };
    ui.page("cookies", content)
}

/// The header that would create this very cookie again.
fn set_cookie_value(cookie: &rustapi::http::BrowserCookie) -> String {
    let mut value = format!("{}={}; Path={}", cookie.name, cookie.value, cookie.path);
    if !cookie.host_only {
        value.push_str(&format!("; Domain={}", cookie.domain));
    }
    if cookie.secure {
        value.push_str("; Secure");
    }
    if cookie.http_only {
        value.push_str("; HttpOnly");
    }
    if !cookie.same_site.is_empty() {
        value.push_str(&format!("; SameSite={}", cookie.same_site));
    }
    if let Some(expires) = cookie
        .expiration_date
        .and_then(|time| chrono::DateTime::from_timestamp(time as i64, 0))
    {
        value.push_str(&format!(
            "; Expires={}",
            expires.format("%a, %d %b %Y %H:%M:%S GMT")
        ));
    }
    value
}
