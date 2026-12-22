use egui::{Color32, CornerRadius, Margin, RichText, Sense, Stroke, Ui, Vec2};

use crate::document::Document;

/// Actions emitted by the tab bar.
#[derive(Debug, Clone)]
pub enum TabAction {
    Select(usize),
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    NewTab,
    CopyPath(String),
}

pub fn show_tab_bar(
    documents: &[Document],
    active_tab: usize,
    dark_mode: bool,
    ui: &mut Ui,
) -> Option<TabAction> {
    let mut action = None;

    let active_bg = if dark_mode {
        Color32::from_rgb(38, 42, 52)
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    let inactive_bg = if dark_mode {
        Color32::from_rgb(26, 29, 36)
    } else {
        Color32::from_rgb(232, 235, 240)
    };
    let accent_color = if dark_mode {
        Color32::from_rgb(92, 184, 116)
    } else {
        Color32::from_rgb(46, 139, 87)
    };
    let dirty_dot_color = Color32::from_rgb(228, 92, 82);
    let border_color = if dark_mode {
        Color32::from_rgb(56, 62, 74)
    } else {
        Color32::from_rgb(198, 204, 214)
    };

    egui::ScrollArea::horizontal()
        .id_salt("rustpad_tab_bar_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;

                for (idx, doc) in documents.iter().enumerate() {
                    let is_active = idx == active_tab;
                    let fill = if is_active { active_bg } else { inactive_bg };

                    let frame = egui::Frame::new()
                        .fill(fill)
                        .stroke(Stroke::new(1.0, border_color))
                        .corner_radius(CornerRadius {
                            nw: 4,
                            ne: 4,
                            sw: 0,
                            se: 0,
                        })
                        .inner_margin(Margin::symmetric(8, 4));

                    let frame_resp = frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;

                            if doc.is_dirty {
                                ui.label(RichText::new("●").size(10.0).color(dirty_dot_color));
                            }

                            let text_color = if is_active {
                                ui.visuals().strong_text_color()
                            } else {
                                ui.visuals().text_color()
                            };
                            let title_resp = ui.add(
                                egui::Label::new(
                                    RichText::new(&doc.title).size(12.5).color(text_color),
                                )
                                .sense(Sense::click()),
                            );

                            if title_resp.clicked() {
                                action = Some(TabAction::Select(idx));
                            }
                            if title_resp.middle_clicked() {
                                action = Some(TabAction::Close(idx));
                            }

                            let close_btn = ui.add(
                                egui::Button::new(RichText::new("×").size(13.0))
                                    .frame(false)
                                    .min_size(Vec2::new(14.0, 14.0)),
                            );
                            if close_btn.clicked() {
                                action = Some(TabAction::Close(idx));
                            }
                        });
                    });

                    // Paint Notepad++-style colored top accent stripe on the active tab.
                    if is_active {
                        let rect = frame_resp.response.rect;
                        let top_bar = egui::Rect::from_min_max(
                            rect.left_top(),
                            egui::pos2(rect.right(), rect.top() + 2.5),
                        );
                        ui.painter().rect_filled(top_bar, 1.0, accent_color);
                    }

                    // Show full file path on hover and right-click context menu.
                    let tab_resp = frame_resp.response.interact(Sense::click());
                    if tab_resp.clicked() && action.is_none() {
                        action = Some(TabAction::Select(idx));
                    }
                    if tab_resp.middle_clicked() {
                        action = Some(TabAction::Close(idx));
                    }

                    if let Some(path) = &doc.path {
                        let path_str = path.display().to_string();
                        tab_resp.clone().on_hover_text(&path_str);
                        tab_resp.context_menu(|ui| {
                            if ui.button("Close").clicked() {
                                action = Some(TabAction::Close(idx));
                                ui.close();
                            }
                            if ui.button("Close Others").clicked() {
                                action = Some(TabAction::CloseOthers(idx));
                                ui.close();
                            }
                            if ui.button("Close All").clicked() {
                                action = Some(TabAction::CloseAll);
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Copy Full Path").clicked() {
                                action = Some(TabAction::CopyPath(path_str.clone()));
                                ui.close();
                            }
                        });
                    } else {
                        tab_resp.context_menu(|ui| {
                            if ui.button("Close").clicked() {
                                action = Some(TabAction::Close(idx));
                                ui.close();
                            }
                            if ui.button("Close Others").clicked() {
                                action = Some(TabAction::CloseOthers(idx));
                                ui.close();
                            }
                            if ui.button("Close All").clicked() {
                                action = Some(TabAction::CloseAll);
                                ui.close();
                            }
                        });
                    }
                }

                ui.add_space(4.0);
                if ui
                    .add(
                        egui::Button::new(RichText::new("+").size(14.0).strong())
                            .min_size(Vec2::new(24.0, 22.0)),
                    )
                    .on_hover_text("New Tab (Ctrl+N)")
                    .clicked()
                {
                    action = Some(TabAction::NewTab);
                }
            });
        });

    action
}
