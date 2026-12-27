use std::collections::BTreeSet;

use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::plugins::manager::{DiscoveredPlugin, PluginManager};
use crate::plugins::registry::{ConfiguredRegistry, RegistryPluginEntry};
use crate::plugins::security::{
    CapabilityDiff, LockedPluginEntry, TrustStatus, VerificationStatus,
};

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

fn entry_is_update(entry: &RegistryPluginEntry, installed: &DiscoveredPlugin) -> bool {
    if installed.manifest.version != entry.version {
        return true;
    }
    match installed.verification.sha256() {
        Some(actual_sha) => !actual_sha.eq_ignore_ascii_case(&entry.wasm_sha256),
        None => true,
    }
}

fn count_available_updates(manager: &PluginManager) -> usize {
    let mut updated_ids: BTreeSet<&str> = BTreeSet::new();
    for (_, index) in &manager.cached_registries {
        for entry in &index.entries {
            if let Some(installed) = manager.plugins.iter().find(|p| p.manifest.id == entry.id) {
                if entry_is_update(entry, installed) {
                    updated_ids.insert(&entry.id);
                }
            }
        }
    }
    updated_ids.len()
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
    let updates_available = count_available_updates(manager);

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
        .default_width(700.0)
        .default_height(540.0)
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
                let catalog_tab_label = if updates_available > 0 {
                    format!(
                        "Signed Registries ({}) • {updates_available} update(s)",
                        manager.registry_store.registries.len()
                    )
                } else {
                    format!(
                        "Signed Registries ({})",
                        manager.registry_store.registries.len()
                    )
                };
                ui.selectable_value(
                    &mut ui_state.tab,
                    PluginManagerTab::Catalog,
                    catalog_tab_label,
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
                    show_installed_tab(manager, card_bg, card_border, dark_mode, ui, &mut action);
                }
                PluginManagerTab::Catalog => {
                    show_catalog_tab(
                        ui_state,
                        manager,
                        updates_available,
                        card_bg,
                        card_border,
                        ui,
                        &mut action,
                    );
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
    dark_mode: bool,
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
                render_plugin_card(plugin, manager, card_bg, card_border, dark_mode, ui, action);
            }
        });
}

fn show_catalog_tab(
    ui_state: &mut PluginManagerUiState,
    manager: &PluginManager,
    updates_available: usize,
    card_bg: Color32,
    card_border: Color32,
    ui: &mut egui::Ui,
    action: &mut Option<PluginManagerAction>,
) {
    let green = Color32::from_rgb(80, 190, 115);
    let amber = Color32::from_rgb(235, 170, 55);
    let red = Color32::from_rgb(235, 90, 85);

    ui.label(
        RichText::new(
            "Decentralized Dual-Key Registries: Each registry index is signed by its operator's pinned Ed25519 key (with expiration + anti-rollback sequence), while each plugin is independently signed by its author. Nothing downloads silently and every install/update requires explicit capability review.",
        )
        .size(11.5)
        .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(4.0);

    // Add registry form
    const OFFICIAL_REGISTRY_NAME: &str = "NotepadRS Official Starter Plugins";
    const OFFICIAL_REGISTRY_URL: &str =
        "https://github.com/chernobog/notepadrs/releases/latest/download/registry.json";
    let official_pubkey = option_env!("NOTEPADRS_OFFICIAL_REGISTRY_PUBKEY")
        .map(str::trim)
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()));
    let has_official = manager
        .registry_store
        .registries
        .iter()
        .any(|r| r.index_source == OFFICIAL_REGISTRY_URL);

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

            ui.horizontal(|ui| {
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

                if !has_official {
                    if let Some(pk) = official_pubkey {
                        if ui
                            .button("+ Add Official Starter Registry")
                            .on_hover_text(
                                "Opt-in preset pinned to the official NotepadRS release registry public key (zero network requests until you click Refresh)",
                            )
                            .clicked()
                        {
                            *action = Some(PluginManagerAction::AddRegistry(ConfiguredRegistry {
                                name: OFFICIAL_REGISTRY_NAME.to_owned(),
                                index_source: OFFICIAL_REGISTRY_URL.to_owned(),
                                pinned_public_key: pk.to_owned(),
                                last_sequence: 0,
                            }));
                        }
                    } else if ui
                        .button("Fill Official Registry URL")
                        .on_hover_text(
                            "Pre-fills the official GitHub Releases registry URL; paste the pinned 64-hex public key from the release notes.",
                        )
                        .clicked()
                    {
                        ui_state.new_reg_name = OFFICIAL_REGISTRY_NAME.to_owned();
                        ui_state.new_reg_url = OFFICIAL_REGISTRY_URL.to_owned();
                    }
                }
            });
        });

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !manager.registry_store.registries.is_empty() && ui_state.busy_status.is_none(),
                egui::Button::new("↻ Check for Updates / Refresh Catalogs"),
            )
            .clicked()
        {
            *action = Some(PluginManagerAction::RefreshRegistries);
        }
        if !manager.cached_registries.is_empty() {
            ui.separator();
            if updates_available > 0 {
                ui.label(
                    RichText::new(format!("Updates available: {updates_available}"))
                        .strong()
                        .size(12.0)
                        .color(amber),
                );
            } else {
                ui.label(
                    RichText::new("All installed plugins up to date")
                        .size(12.0)
                        .color(green),
                );
            }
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
                        "Click \"Check for Updates / Refresh Catalogs\" to fetch and verify plugin listings.",
                    )
                    .italics()
                    .size(12.0)
                    .color(ui.visuals().weak_text_color()),
                );
                return;
            }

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
                    let pinned = manager.lockfile.plugins.get(&entry.id);
                    let is_update = installed.is_some_and(|p| entry_is_update(entry, p));
                    let status_label = match installed {
                        None => ("Available", Color32::from_rgb(100, 170, 240)),
                        Some(_) if is_update => ("Update Available", amber),
                        Some(_) => ("Installed", green),
                    };

                    Frame::new()
                        .fill(card_bg)
                        .stroke(Stroke::new(1.0, card_border))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&entry.name).strong().size(13.0));
                                let version_text = match installed {
                                    Some(p) if is_update => {
                                        format!("v{} -> v{}", p.manifest.version, entry.version)
                                    }
                                    _ => format!("v{}", entry.version),
                                };
                                ui.label(
                                    RichText::new(version_text)
                                        .size(11.5)
                                        .color(if is_update {
                                            amber
                                        } else {
                                            ui.visuals().weak_text_color()
                                        }),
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

                            // Pre-download signer mismatch warning if already pinned under a different author key.
                            if let Some(locked) = pinned {
                                if let Some(ref pinned_key) = locked.public_key {
                                    if !pinned_key.eq_ignore_ascii_case(&entry.author_public_key) {
                                        ui.label(
                                            RichText::new(format!(
                                                "⚠ SIGNER KEY DIFFERS from pinned key ({}… -> {}…)",
                                                &pinned_key[..pinned_key.len().min(12)],
                                                &entry.author_public_key
                                                    [..entry.author_public_key.len().min(12)]
                                            ))
                                            .size(11.5)
                                            .strong()
                                            .color(red),
                                        );
                                    }
                                }
                            }

                            // Show capability diff inline when updating an already-pinned plugin.
                            if let Some(locked) = pinned.filter(|_| is_update) {
                                let diff = CapabilityDiff::compute(
                                    &locked.approved_capabilities,
                                    &entry.capabilities,
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Capability diff:").size(11.0).strong(),
                                    );
                                    if !diff.has_changes() {
                                        ui.label(
                                            RichText::new("No capability changes")
                                                .size(11.0)
                                                .color(green),
                                        );
                                    } else {
                                        for cap in &diff.added {
                                            ui.label(
                                                RichText::new(format!("[+ {}]", cap.as_str()))
                                                    .size(10.5)
                                                    .strong()
                                                    .monospace()
                                                    .color(red),
                                            )
                                            .on_hover_text(format!(
                                                "ADDED: {} (Risk: {})",
                                                cap.description(),
                                                cap.risk().label()
                                            ));
                                        }
                                        for cap in &diff.removed {
                                            ui.label(
                                                RichText::new(format!("[- {}]", cap.as_str()))
                                                    .size(10.5)
                                                    .monospace()
                                                    .color(green),
                                            )
                                            .on_hover_text("REMOVED from this version");
                                        }
                                        for cap in &diff.unchanged {
                                            ui.label(
                                                RichText::new(format!("[= {}]", cap.as_str()))
                                                    .size(10.5)
                                                    .monospace()
                                                    .color(ui.visuals().weak_text_color()),
                                            );
                                        }
                                    }
                                });
                            } else if !entry.capabilities.is_empty() {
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
                            let btn_text = if is_update {
                                "Download Update & Review"
                            } else if installed.is_some() {
                                "Re-download & Review"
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
    dark_mode: bool,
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

    let show_upgrade_diff = matches!(
        plugin.trust,
        TrustStatus::BinaryChanged { .. }
            | TrustStatus::SignerChanged { .. }
            | TrustStatus::CapabilityEscalation { .. }
    );
    let pinned_entry = manager.lockfile.plugins.get(&plugin.manifest.id);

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
                TrustStatus::BinaryChanged { .. } => {
                    ui.label(
                        RichText::new(
                            "Plugin binary changed on disk. Review the side-by-side diff below before re-approving.",
                        )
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
                TrustStatus::CapabilityEscalation { .. } => {
                    ui.label(
                        RichText::new(
                            "PRIVILEGE ESCALATION: This update requests new capabilities not in your pinned lockfile.",
                        )
                        .size(11.5)
                        .strong()
                        .color(red),
                    );
                }
                _ => {}
            }

            if show_upgrade_diff {
                if let Some(pinned) = pinned_entry {
                    ui.add_space(4.0);
                    render_upgrade_diff_box(plugin, pinned, dark_mode, ui);
                }
            } else if !plugin.manifest.capabilities.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Capabilities:").size(11.5).strong());
                    for cap in &plugin.manifest.capabilities {
                        ui.label(
                            RichText::new(format!("[{}]", cap.as_str()))
                                .size(11.0)
                                .monospace(),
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

fn short_hex(s: &str) -> String {
    if s.len() > 16 {
        format!("{}…", &s[..16])
    } else {
        s.to_owned()
    }
}

fn render_upgrade_diff_box(
    plugin: &DiscoveredPlugin,
    pinned: &LockedPluginEntry,
    dark_mode: bool,
    ui: &mut egui::Ui,
) {
    let green = Color32::from_rgb(80, 190, 115);
    let amber = Color32::from_rgb(235, 170, 55);
    let red = Color32::from_rgb(235, 90, 85);

    let box_bg = if dark_mode {
        Color32::from_rgb(24, 27, 35)
    } else {
        Color32::from_rgb(252, 249, 242)
    };
    let box_border = if matches!(
        plugin.trust,
        TrustStatus::SignerChanged { .. } | TrustStatus::CapabilityEscalation { .. }
    ) {
        red
    } else {
        amber
    };

    let actual_sha = plugin.verification.sha256().unwrap_or("n/a");
    let sha_changed = !pinned.sha256.eq_ignore_ascii_case(actual_sha);
    let pinned_pk = pinned.public_key.as_deref().unwrap_or("(unsigned)");
    let actual_pk = plugin.verification.public_key().unwrap_or("(unsigned)");
    let pk_changed = pinned.public_key.as_deref() != plugin.verification.public_key();
    let version_changed = pinned.version != plugin.manifest.version;

    let diff =
        CapabilityDiff::compute(&pinned.approved_capabilities, &plugin.manifest.capabilities);

    Frame::new()
        .fill(box_bg)
        .stroke(Stroke::new(1.0, box_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.label(
                RichText::new("Side-by-Side Upgrade Diff (Pinned vs New)")
                    .strong()
                    .size(11.5),
            );
            ui.add_space(4.0);

            egui::Grid::new(("plugin_upgrade_diff", &plugin.manifest.id))
                .num_columns(3)
                .spacing([14.0, 3.0])
                .striped(true)
                .show(ui, |ui| {
                    ui.label(RichText::new("Field").strong().size(11.0));
                    ui.label(RichText::new("Pinned (Approved)").strong().size(11.0));
                    ui.label(RichText::new("New on Disk").strong().size(11.0));
                    ui.end_row();

                    ui.label(RichText::new("Version").size(11.0));
                    ui.label(
                        RichText::new(format!("v{}", pinned.version))
                            .monospace()
                            .size(11.0),
                    );
                    ui.label(
                        RichText::new(format!("v{}", plugin.manifest.version))
                            .monospace()
                            .size(11.0)
                            .color(if version_changed {
                                amber
                            } else {
                                ui.visuals().text_color()
                            }),
                    );
                    ui.end_row();

                    ui.label(RichText::new("SHA-256").size(11.0));
                    ui.label(
                        RichText::new(short_hex(&pinned.sha256))
                            .monospace()
                            .size(11.0),
                    )
                    .on_hover_text(&pinned.sha256);
                    ui.label(
                        RichText::new(short_hex(actual_sha))
                            .monospace()
                            .size(11.0)
                            .color(if sha_changed {
                                amber
                            } else {
                                ui.visuals().text_color()
                            }),
                    )
                    .on_hover_text(actual_sha);
                    ui.end_row();

                    ui.label(RichText::new("Signer Key").size(11.0));
                    ui.label(RichText::new(short_hex(pinned_pk)).monospace().size(11.0))
                        .on_hover_text(pinned_pk);
                    let pk_text = RichText::new(short_hex(actual_pk))
                        .monospace()
                        .size(11.0)
                        .color(if pk_changed { red } else { green });
                    let pk_text = if pk_changed {
                        pk_text.strong()
                    } else {
                        pk_text
                    };
                    ui.label(pk_text).on_hover_text(actual_pk);
                    ui.end_row();
                });

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Capabilities:").strong().size(11.0));
                if !diff.has_changes() {
                    ui.label(RichText::new("No changes").size(11.0).color(green));
                }
                for cap in &diff.added {
                    ui.label(
                        RichText::new(format!("[+ {}]", cap.as_str()))
                            .size(10.5)
                            .strong()
                            .monospace()
                            .color(red),
                    )
                    .on_hover_text(format!(
                        "NEWLY REQUESTED: {} (Risk: {})",
                        cap.description(),
                        cap.risk().label()
                    ));
                }
                for cap in &diff.removed {
                    ui.label(
                        RichText::new(format!("[- {}]", cap.as_str()))
                            .size(10.5)
                            .monospace()
                            .color(green),
                    )
                    .on_hover_text("REMOVED in this version");
                }
                for cap in &diff.unchanged {
                    ui.label(
                        RichText::new(format!("[= {}]", cap.as_str()))
                            .size(10.5)
                            .monospace()
                            .color(ui.visuals().weak_text_color()),
                    )
                    .on_hover_text(format!(
                        "Unchanged: {} (Risk: {})",
                        cap.description(),
                        cap.risk().label()
                    ));
                }
            });
        });
}
