//! Request history panel

use crate::models::{ApiRequest, RequestHistory};
use egui::Context;

/// Action from history panel
#[derive(Debug, Clone)]
pub enum HistoryAction {
    LoadRequest(Box<ApiRequest>),
    ClearHistory,
}

/// Render history panel
pub fn render_history_panel(
    ctx: &Context,
    show: &mut bool,
    history: &RequestHistory,
) -> Option<HistoryAction> {
    if !*show {
        return None;
    }

    let mut action: Option<HistoryAction> = None;

    let mut open = true;
    egui::Window::new("Request History")
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size([500.0, 400.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{} requests in history", history.entries.len()));

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("🗑 Clear All").clicked() {
                        action = Some(HistoryAction::ClearHistory);
                    }
                });
            });

            ui.label("History omits bodies and redacts credentials. Review before sending.");
            ui.separator();

            if history.entries.is_empty() {
                // Leave the footer outside a bounded empty-state area. Filling all
                // remaining height here makes an auto-sized window grow each frame.
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 80.0),
                    egui::Layout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        ui.label("No requests in history");
                    },
                );
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for entry in &history.entries {
                        ui.horizontal(|ui| {
                            // Method badge
                            let method_color =
                                super::theme::readable(ui.ctx(), entry.request.method.color());
                            ui.label(
                                egui::RichText::new(entry.request.method.as_str())
                                    .color(method_color)
                                    .strong()
                                    .size(10.0),
                            );

                            // Status badge
                            if let Some(ref resp) = entry.response {
                                let status_color =
                                    super::theme::readable(ui.ctx(), resp.status_color());
                                ui.label(
                                    egui::RichText::new(format!("{}", resp.status))
                                        .color(status_color)
                                        .size(10.0),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new("ERR")
                                        .color(ui.visuals().error_fg_color)
                                        .size(10.0),
                                );
                            }

                            // URL (truncated)
                            let url_display = rustapi::utils::truncate_str(&entry.request.url, 50);

                            if ui.link(&url_display).clicked() {
                                action = Some(HistoryAction::LoadRequest(Box::new(
                                    entry.request.clone(),
                                )));
                            }

                            // Timestamp
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(
                                            entry.timestamp.format("%H:%M:%S").to_string(),
                                        )
                                        .weak()
                                        .size(10.0),
                                    );
                                },
                            );
                        });
                        ui.add_space(2.0);
                    }
                });
            }

            ui.add_space(8.0);

            if ui.button("Close").clicked() {
                *show = false;
            }
        });
    if !open {
        *show = false;
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_panel_renders_long_unicode_urls() {
        let ctx = Context::default();
        let mut history = RequestHistory::new(10);
        history.add(
            ApiRequest {
                url: format!("https://test/{}", "🦀".repeat(60)),
                ..Default::default()
            },
            None,
        );
        let mut open = true;
        for _ in 0..2 {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                assert!(render_history_panel(ui.ctx(), &mut open, &history).is_none());
            });
            output.textures_delta.clear();
        }
        assert!(open);
    }
}
