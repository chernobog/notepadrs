use egui::{Color32, CornerRadius, Margin, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

use crate::document::Document;

/// Tracks active pointer drag-to-reorder state across frames.
#[derive(Debug, Default)]
pub struct TabDragState {
    pub dragging_idx: Option<usize>,
}

/// Actions emitted by the tab bar.
#[derive(Debug, Clone)]
pub enum TabAction {
    Select(usize),
    Close(usize),
    CloseOthers(usize),
    CloseAll,
    NewTab,
    Move { from: usize, to: usize },
    OpenInSplit(usize),
    CopyPath(String),
}

pub fn show_tab_bar(
    documents: &[Document],
    active_tab: usize,
    split_tab: Option<usize>,
    dark_mode: bool,
    drag_state: &mut TabDragState,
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
    let dragging_bg = if dark_mode {
        Color32::from_rgb(52, 60, 76)
    } else {
        Color32::from_rgb(218, 228, 244)
    };
    let accent_color = if dark_mode {
        Color32::from_rgb(92, 184, 116)
    } else {
        Color32::from_rgb(46, 139, 87)
    };
    let split_accent_color = if dark_mode {
        Color32::from_rgb(90, 155, 230)
    } else {
        Color32::from_rgb(45, 115, 200)
    };
    let dirty_dot_color = Color32::from_rgb(228, 92, 82);
    let border_color = if dark_mode {
        Color32::from_rgb(56, 62, 74)
    } else {
        Color32::from_rgb(198, 204, 214)
    };

    let mut tab_rects: Vec<Rect> = Vec::with_capacity(documents.len());

    egui::ScrollArea::horizontal()
        .id_salt("notepadrs_tab_bar_scroll")
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;

                for (idx, doc) in documents.iter().enumerate() {
                    let is_active = idx == active_tab;
                    let is_split_tab = split_tab == Some(idx);
                    let is_dragging = drag_state.dragging_idx == Some(idx);

                    let fill = if is_dragging {
                        dragging_bg
                    } else if is_active {
                        active_bg
                    } else {
                        inactive_bg
                    };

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
                                .sense(Sense::click_and_drag()),
                            );

                            if title_resp.clicked() {
                                action = Some(TabAction::Select(idx));
                            }
                            if title_resp.middle_clicked() {
                                action = Some(TabAction::Close(idx));
                            }
                            if title_resp.drag_started() {
                                drag_state.dragging_idx = Some(idx);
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

                    let rect = frame_resp.response.rect;
                    tab_rects.push(rect);

                    // Paint Notepad++-style colored top accent stripe on active / split tabs.
                    if is_active {
                        let top_bar = Rect::from_min_max(
                            rect.left_top(),
                            Pos2::new(rect.right(), rect.top() + 2.5),
                        );
                        ui.painter().rect_filled(top_bar, 1.0, accent_color);
                    } else if is_split_tab {
                        let top_bar = Rect::from_min_max(
                            rect.left_top(),
                            Pos2::new(rect.right(), rect.top() + 2.5),
                        );
                        ui.painter().rect_filled(top_bar, 1.0, split_accent_color);
                    }

                    // Whole-tab click, drag-to-reorder, hover tooltip, and context menu.
                    let tab_resp = frame_resp.response.interact(Sense::click_and_drag());
                    if tab_resp.clicked() && action.is_none() {
                        action = Some(TabAction::Select(idx));
                    }
                    if tab_resp.middle_clicked() {
                        action = Some(TabAction::Close(idx));
                    }
                    if tab_resp.drag_started() {
                        drag_state.dragging_idx = Some(idx);
                    }

                    let path_str = doc.path.as_ref().map(|p| p.display().to_string());
                    if let Some(ref p) = path_str {
                        tab_resp.clone().on_hover_text(p);
                    }
                    tab_resp.context_menu(|ui| {
                        if ui.button("Open in Split View").clicked() {
                            action = Some(TabAction::OpenInSplit(idx));
                            ui.close();
                        }
                        ui.separator();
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
                        if let Some(ref p) = path_str {
                            ui.separator();
                            if ui.button("Copy Full Path").clicked() {
                                action = Some(TabAction::CopyPath(p.clone()));
                                ui.close();
                            }
                        }
                    });
                }

                // Draw insertion indicator and handle drop when dragging a tab.
                if let Some(from_idx) = drag_state.dragging_idx {
                    if let Some(pointer) = ui.ctx().pointer_interact_pos() {
                        let target_idx = compute_drop_index(&tab_rects, pointer.x, from_idx);

                        if target_idx != from_idx && !tab_rects.is_empty() {
                            let indicator_x = if target_idx < from_idx {
                                tab_rects[target_idx].left() - 1.0
                            } else {
                                tab_rects[target_idx].right() + 1.0
                            };
                            let top = tab_rects[0].top();
                            let bottom = tab_rects[0].bottom();
                            ui.painter().line_segment(
                                [Pos2::new(indicator_x, top), Pos2::new(indicator_x, bottom)],
                                Stroke::new(2.5, accent_color),
                            );
                        }

                        if ui.input(|i| i.pointer.any_released()) {
                            if target_idx != from_idx {
                                action = Some(TabAction::Move {
                                    from: from_idx,
                                    to: target_idx,
                                });
                            }
                            drag_state.dragging_idx = None;
                        }
                    } else if !ui.input(|i| i.pointer.primary_down()) {
                        drag_state.dragging_idx = None;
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

/// Maps a horizontal pointer coordinate to the target tab index during drag-and-drop.
fn compute_drop_index(rects: &[Rect], pointer_x: f32, fallback: usize) -> usize {
    if rects.is_empty() {
        return fallback;
    }
    for (idx, rect) in rects.iter().enumerate() {
        if pointer_x <= rect.center().x {
            return idx;
        }
    }
    rects.len() - 1
}
