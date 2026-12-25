use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::plugins::manager::{DiscoveredPlugin, PluginManager};
use crate::plugins::registry::{ConfiguredRegistry, RegistryPluginEntry};
use crate::plugins::security::{TrustStatus, VerificationStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PluginManagerTab {
    #[default]
    Installed,
    Catalog,
}

#[derive(Debug, Default)]
pub struct PluginManagerUiState {
    pub open: bool,
    pub tab: PluginManagerTab,
    pub new_reg_name: String,
    pub new_reg_url: String,
    pub new_reg_pubkey: String,
    pub busy_status: Option<String>,
}

/// Actions emitted by the Plugin Manager dialog.
#[derive(Debug, Clone)]
pub enum PluginManagerAction {
    InstallFolderDialog,
    Reload,
    SetDeveloperMode(bool),
    Approve(String),
    SetEnabled {
        plugin_id: String,
        enabled: bool,
    },
    Revoke(String),
    RunCommand {
        plugin_id: String,
        command_id: String,
    },
    AddRegistry(ConfiguredRegistry),
    RemoveRegistry(usize),
    RefreshRegistries,
    InstallFromRegistry {
        registry_source: String,
        entry: Box<RegistryPluginEntry>,
    },
}

pub fn show_plugin_manager(
    ui_state: &mut PluginManagerUiState,
    manager: &PluginManager,
    dark_mode: bool,
    ctx: &egui::Context,
) -> Option<PluginManagerAction> {
    if !ui_state.open {
        return None;
    }

    let mut action = None;
    let mut keep_open = ui_state.open;

    let card_bg = if dark_mode {
        Color32::from_rgb(32, 36, 45)
    } else {
        Color32::from_rgb(246, 248, 252)
    };
    let card_border = if dark_mode {
        Color32::from_rgb(56, 62, 76)
    } else {
        Color32::from_rgb(208, 214, 224)
    };

    egui::Window::new("Plugin Manager (Sandboxed WASM)")
        .collapsible(false)
        .resizable(true)
        .default_width(680.0)
        .default_height(520.0)
        .open(&mut keep_open)
        .show(ctx, |ui| {
            if manager.safe_mode {
                Frame::new()
                    .fill(Color32::from_rgba_unmultiplied(230, 140, 40, 45))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(230, 140, 40)))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "SAFE MODE ACTIVE (--safe-mode): All plugin execution is blocked.",
                            )
                            .strong()
                            .color(Color32::from_rgb(240, 165, 60)),
                        );
                    });
                ui.add_space(6.0);
            }

            // Tab switcher: Installed | Signed Registries & Catalog
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut ui_state.tab,
                    PluginManagerTab::Installed,
                    format!("Installed ({})", manager.plugins.len()),
                );
                ui.selectable_value(
                    &mut ui_state.tab,
                    PluginManagerTab::Catalog,
                    format!(
                        "Signed Registries ({})",
                        manager.registry_store.registries.len()
                    ),
                );
                if let Some(ref busy) = ui_state.busy_status {
                    ui.separator();
                    ui.label(
                        RichText::new(busy)
                            .size(11.5)
                            .color(ui.visuals().hyperlink_color),
                    );
                }
            });
            ui.separator();

            match ui_state.tab {
                PluginManagerTab::Installed => {
                    show_installed_tab(manager, card_bg, card_border, ui, &mut action);
                }
                PluginManagerTab::Catalog => {
                    show_catalog_tab(ui_state, manager, card_bg, card_border, ui, &mut action);
                }
            }
        });

    ui_state.open = keep_open;
    action
}

fn show_installed_tab(
    manager: &PluginManager,
    card_bg: Color32,
    card_border: Color32,
    ui: &mut egui::Ui,
    action: &mut Option<PluginManagerAction>,
) {
    ui.horizontal(|ui| {
        if ui.button("Install Plugin Folder...").clicked() {
            *action = Some(PluginManagerAction::InstallFolderDialog);
        }
        if ui.button("↻ Reload & Verify").clicked() {
            *action = Some(PluginManagerAction::Reload);
        }
        ui.separator();
        let mut dev_mode = manager.developer_mode();
        if ui
            .checkbox(&mut dev_mode, "Developer Mode (allow unsigned local WASM)")
            .on_hover_text(
                "Off by default. Enable only when testing your own locally built unsigned .wasm plugins. Signed hash/signature tampering is always blocked.",
            )
            .changed()
        {
            *action = Some(PluginManagerAction::SetDeveloperMode(dev_mode));
        }
    });

    ui.label(
        RichText::new(format!(
            "Plugins directory: {}",
            manager.plugins_dir().display()
        ))
        .size(11.5)
        .color(ui.visuals().weak_text_color()),
    );

    ui.separator();

    if !manager.load_errors.is_empty() {
        for err in &manager.load_errors {
            ui.label(
                RichText::new(format!("Load error: {err}"))
                    .size(11.5)
                    .color(Color32::from_rgb(235, 95, 90)),
            );
        }
        ui.separator();
    }

    if manager.plugins.is_empty() {
        ui.add_space(12.0);
        ui.label("No WASM plugins installed yet.");
        ui.label(
            RichText::new(
                "Install from a local signed plugin folder or add a signed registry in the Signed Registries tab. Every plugin runs in an isolated WebAssembly sandbox with zero filesystem or network access.",
            )
            .size(12.0)
            .color(ui.visuals().weak_text_color()),
        );
        return;
    }

    egui::ScrollArea::vertical()
        .id_salt("notepadrs_plugin_manager_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for plugin in &manager.plugins {
                render_plugin_card(plugin, manager, card_bg, card_border, ui, action);
            }
        });
}

fn show_catalog_tab(
    ui_state: &mut PluginManagerUiState,
    manager: &PluginManager,
    card_bg: Color32,
    card_border: Color32,
    ui: &mut egui::Ui,
    action: &mut Option<PluginManagerAction>,
) {
    ui.label(
        RichText::new(
            "Decentralized Dual-Key Registries: Each registry index is signed by its operator's pinned Ed25519 key (with expiration + anti-rollback sequence), while each plugin is independently signed by its author. Nothing downloads silently and every install/update requires explicit capability review.",
        )
        .size(11.5)
        .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(4.0);

    // Add registry form
    egui::CollapsingHeader::new("Add Signed Registry")
        .default_open(manager.registry_store.registries.is_empty())
        .show(ui, |ui| {
            egui::Grid::new("add_registry_grid")
                .num_columns(2)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    ui.label("Name:");
                    ui.add(
                        egui::TextEdit::singleline(&mut ui_state.new_reg_name)
                            .hint_text("e.g. NotepadRS First-Party / Community Feed")
                            .desired_width(420.0),
                    );
                    ui.end_row();

                    ui.label("Index URL / Path:");
                    ui.add(
                        egui::TextEdit::singleline(&mut ui_state.new_reg_url)
                            .hint_text("https://.../registry.json (or local path)")
                            .desired_width(420.0),
                    );
                    ui.end_row();

                    ui.label("Pinned Public Key:");
                    ui.add(
                        egui::TextEdit::singleline(&mut ui_state.new_reg_pubkey)
                            .hint_text("64-hex-char Ed25519 verifying key")
                            .desired_width(420.0),
                    );
                    ui.end_row();
                });

            if ui.button("Add Registry").clicked() {
                *action = Some(PluginManagerAction::AddRegistry(ConfiguredRegistry {
                    name: ui_state.new_reg_name.clone(),
                    index_source: ui_state.new_reg_url.clone(),
                    pinned_public_key: ui_state.new_reg_pubkey.clone(),
                    last_sequence: 0,
                }));
                ui_state.new_reg_name.clear();
                ui_state.new_reg_url.clear();
                ui_state.new_reg_pubkey.clear();
            }
        });

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !manager.registry_store.registries.is_empty() && ui_state.busy_status.is_none(),
                egui::Button::new("↻ Refresh Signed Catalogs"),
            )
            .clicked()
        {
            *action = Some(PluginManagerAction::RefreshRegistries);
        }
    });

    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("notepadrs_registry_catalog_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Configured registries list
            if !manager.registry_store.registries.is_empty() {
                ui.label(RichText::new("Configured Registries").strong().size(12.0));
                for (idx, reg) in manager.registry_store.registries.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&reg.name).strong().size(12.0));
                        ui.label(
                            RichText::new(format!(
                                "seq≥{} • key:{}… • {}",
                                reg.last_sequence,
                                &reg.pinned_public_key[..reg.pinned_public_key.len().min(12)],
                                reg.index_source
                            ))
                            .monospace()
                            .size(11.0)
                            .color(ui.visuals().weak_text_color()),
                        );
                        if ui.small_button("Remove").clicked() {
                            *action = Some(PluginManagerAction::RemoveRegistry(idx));
                        }
                    });
                }
                ui.separator();
            }

            if manager.cached_registries.is_empty() {
                ui.label(
                    RichText::new(
                        "Click \"Refresh Signed Catalogs\" to fetch and verify plugin listings.",
                    )
                    .italics()
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
                );
                return;
            }

            let green = Color32::from_rgb(80, 190, 115);
            let amber = Color32::from_rgb(235, 170, 55);

            for (source, index) in &manager.cached_registries {
                ui.label(
                    RichText::new(format!(
                        "{}  (seq #{}, {} plugin(s))",
                        index.name,
                        index.sequence,
                        index.entries.len()
                    ))
                    .strong()
                    .size(13.0),
                );
                ui.add_space(4.0);

                for entry in &index.entries {
                    let installed = manager.plugins.iter().find(|p| p.manifest.id == entry.id);
                    let status_label = match installed {
                        None => ("Available", Color32::from_rgb(100, 170, 240)),
                        Some(p) if p.manifest.version == entry.version => ("Installed", green),
                        Some(_) => ("Update Available", amber),
                    };

                    Frame::new()
                        .fill(card_bg)
                        .stroke(Stroke::new(1.0, card_border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&entry.name).strong().size(13.0));
                                ui.label(
                                    RichText::new(format!("v{}", entry.version))
                                        .size(11.5)
                                        .color(ui.visuals().weak_text_color()),
                                );
                                ui.label(
                                    RichText::new(format!("[{}]", status_label.0))
                                        .size(11.0)
                                        .strong()
                                        .color(status_label.1),
                                );
                            });
                            if !entry.description.is_empty() {
                                ui.label(RichText::new(&entry.description).size(12.0));
                            }
                            ui.label(
                                RichText::new(format!(
                                    "ID: {} • Author Key: {}… • SHA-256: {}…",
                                    entry.id,
                                    &entry.author_public_key
                                        [..entry.author_public_key.len().min(12)],
                                    &entry.wasm_sha256[..entry.wasm_sha256.len().min(12)]
                                ))
                                .monospace()
                                .size(11.0)
                                .color(ui.visuals().weak_text_color()),
                            );
                            if !entry.capabilities.is_empty() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Capabilities:").size(11.0).strong());
                                    for cap in &entry.capabilities {
                                        ui.label(
                                            RichText::new(format!("[{}]", cap.as_str()))
                                                .size(10.5)
                                                .monospace(),
                                        );
                                    }
                                });
                            }
                            ui.add_space(4.0);
                            let btn_text = if installed.is_some() {
                                "Download Update & Review"
                            } else {
                                "Download & Review"
                            };
                            if ui
                                .add_enabled(
                                    ui_state.busy_status.is_none(),
                                    egui::Button::new(btn_text),
                                )
                                .clicked()
                            {
                                *action = Some(PluginManagerAction::InstallFromRegistry {
                                    registry_source: source.clone(),
                                    entry: Box::new(entry.clone()),
                                });
                            }
                        });
                    ui.add_space(4.0);
                }
            }
        });
}

fn render_plugin_card(
    plugin: &DiscoveredPlugin,
    manager: &PluginManager,
    card_bg: Color32,
    card_border: Color32,
    ui: &mut egui::Ui,
    action: &mut Option<PluginManagerAction>,
) {
    let green = Color32::from_rgb(80, 190, 115);
    let amber = Color32::from_rgb(235, 170, 55);
    let red = Color32::from_rgb(235, 90, 85);
    let blue = Color32::from_rgb(100, 170, 240);

    let (badge_text, badge_color) = match &plugin.trust {
        TrustStatus::Trusted => ("TRUSTED", green),
        TrustStatus::Disabled => ("DISABLED", Color32::GRAY),
        TrustStatus::PendingApproval => ("PENDING APPROVAL", blue),
        TrustStatus::UnsignedBlocked => ("UNSIGNED BLOCKED", amber),
        TrustStatus::BinaryChanged { .. } => ("BINARY CHANGED", amber),
        TrustStatus::SignerChanged { .. } => ("SIGNER KEY CHANGED", red),
        TrustStatus::CapabilityEscalation { .. } => ("CAPABILITY ESCALATION", red),
        TrustStatus::Tampered(_) => ("TAMPERED / BLOCKED", red),
    };

    let (sig_text, sig_color) = match &plugin.verification {
        VerificationStatus::VerifiedSigned { .. } => ("Ed25519 Signed", green),
        VerificationStatus::Unsigned { .. } => ("Unsigned", amber),
        VerificationStatus::HashMismatch { .. } => ("SHA-256 Mismatch", red),
        VerificationStatus::InvalidSignature { .. } => ("Invalid Signature", red),
    };

    Frame::new()
        .fill(card_bg)
        .stroke(Stroke::new(1.0, card_border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&plugin.manifest.name).strong().size(14.0));
                ui.label(
                    RichText::new(format!("v{}", plugin.manifest.version))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.label(
                    RichText::new(format!("[{badge_text}]"))
                        .size(11.0)
                        .strong()
                        .color(badge_color),
                );
                ui.label(RichText::new(format!("• {sig_text}")).size(11.0).color(sig_color));
            });

            if !plugin.manifest.description.is_empty() {
                ui.label(RichText::new(&plugin.manifest.description).size(12.0));
            }

            let sha_preview = plugin
                .verification
                .sha256()
                .map(|h| &h[..h.len().min(16)])
                .unwrap_or("n/a");
            let meta = format!(
                "ID: {}   •   SHA-256: {}…   •   Sandbox: {} MB RAM / {}M fuel",
                plugin.manifest.id,
                sha_preview,
                plugin.manifest.limits.effective_memory_bytes() / (1024 * 1024),
                plugin.manifest.limits.effective_fuel() / 1_000_000,
            );
            let meta_resp = ui.label(
                RichText::new(meta)
                    .size(11.0)
                    .monospace()
                    .color(ui.visuals().weak_text_color()),
            );
            if let Some(full_sha) = plugin.verification.sha256() {
                let mut tip = format!("SHA-256: {full_sha}");
                if let Some(pk) = plugin.verification.public_key() {
                    tip.push_str(&format!("\nEd25519 Public Key: {pk}"));
                }
                meta_resp.on_hover_text(tip);
            }

            match &plugin.trust {
                TrustStatus::Tampered(reason) => {
                    ui.label(RichText::new(format!("Blocked: {reason}")).size(11.5).color(red));
                }
                TrustStatus::UnsignedBlocked => {
                    ui.label(
                        RichText::new(
                            "Blocked because this plugin is unsigned. Enable Developer Mode above to test local unsigned plugins.",
                        )
                        .size(11.5)
                        .color(amber),
                    );
                }
                TrustStatus::BinaryChanged {
                    pinned_sha256,
                    actual_sha256,
                } => {
                    ui.label(
                        RichText::new(format!(
                            "Warning: plugin binary changed on disk ({}… -> {}…). Review before re-approving.",
                            &pinned_sha256[..pinned_sha256.len().min(12)],
                            &actual_sha256[..actual_sha256.len().min(12)]
                        ))
                        .size(11.5)
                        .color(amber),
                    );
                }
                TrustStatus::SignerChanged { .. } => {
                    ui.label(
                        RichText::new(
                            "SUPPLY-CHAIN WARNING: Signing key changed from the previously pinned key! Verify the author before re-approving.",
                        )
                        .size(11.5)
                        .strong()
                        .color(red),
                    );
                }
                TrustStatus::CapabilityEscalation { added } => {
                    let added_names: Vec<&str> = added.iter().map(|c| c.as_str()).collect();
                    ui.label(
                        RichText::new(format!(
                            "PRIVILEGE ESCALATION: Requests new capability(s): {}",
                            added_names.join(", ")
                        ))
                        .size(11.5)
                        .strong()
                        .color(red),
                    );
                }
                _ => {}
            }

            if !plugin.manifest.capabilities.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Capabilities:").size(11.5).strong());
                    for cap in &plugin.manifest.capabilities {
                        let is_escalated = matches!(
                            &plugin.trust,
                            TrustStatus::CapabilityEscalation { added } if added.contains(cap)
                        );
                        let cap_color = if is_escalated {
                            red
                        } else {
                            ui.visuals().text_color()
                        };
                        ui.label(
                            RichText::new(format!("[{}]", cap.as_str()))
                                .size(11.0)
                                .monospace()
                                .color(cap_color),
                        )
                        .on_hover_text(format!(
                            "{} (Risk: {})",
                            cap.description(),
                            cap.risk().label()
                        ));
                    }
                });
            }

            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                let can_approve = !plugin.verification.is_hard_blocked()
                    && !matches!(plugin.trust, TrustStatus::UnsignedBlocked);

                match &plugin.trust {
                    TrustStatus::Trusted => {
                        if ui.button("Disable").clicked() {
                            *action = Some(PluginManagerAction::SetEnabled {
                                plugin_id: plugin.manifest.id.clone(),
                                enabled: false,
                            });
                        }
                        if ui.button("Revoke Trust").clicked() {
                            *action = Some(PluginManagerAction::Revoke(plugin.manifest.id.clone()));
                        }
                    }
                    TrustStatus::Disabled => {
                        if ui.button("Enable").clicked() {
                            *action = Some(PluginManagerAction::SetEnabled {
                                plugin_id: plugin.manifest.id.clone(),
                                enabled: true,
                            });
                        }
                        if ui.button("Revoke Trust").clicked() {
                            *action = Some(PluginManagerAction::Revoke(plugin.manifest.id.clone()));
                        }
                    }
                    TrustStatus::PendingApproval
                    | TrustStatus::BinaryChanged { .. }
                    | TrustStatus::SignerChanged { .. }
                    | TrustStatus::CapabilityEscalation { .. } => {
                        if can_approve {
                            let label = if matches!(plugin.trust, TrustStatus::PendingApproval) {
                                "Approve & Enable"
                            } else {
                                "Re-Approve & Pin"
                            };
                            if ui.button(label).clicked() {
                                *action =
                                    Some(PluginManagerAction::Approve(plugin.manifest.id.clone()));
                            }
                        }
                    }
                    TrustStatus::Tampered(_) | TrustStatus::UnsignedBlocked => {}
                }

                if plugin.trust.can_execute() && !manager.safe_mode {
                    ui.separator();
                    for cmd in &plugin.manifest.commands {
                        if ui.small_button(&cmd.title).clicked() {
                            *action = Some(PluginManagerAction::RunCommand {
                                plugin_id: plugin.manifest.id.clone(),
                                command_id: cmd.id.clone(),
                            });
                        }
                    }
                }
            });
        });
}
