use egui::{Color32, CornerRadius, Frame, Margin, RichText, Stroke};

use crate::plugins::manager::{DiscoveredPlugin, PluginManager};
use crate::plugins::security::{TrustStatus, VerificationStatus};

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
}

pub fn show_plugin_manager(
    open: &mut bool,
    manager: &PluginManager,
    dark_mode: bool,
    ctx: &egui::Context,
) -> Option<PluginManagerAction> {
    if !*open {
        return None;
    }

    let mut action = None;
    let mut keep_open = *open;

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
        .default_width(640.0)
        .default_height(480.0)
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

            // Header controls
            ui.horizontal(|ui| {
                if ui.button("Install Plugin Folder...").clicked() {
                    action = Some(PluginManagerAction::InstallFolderDialog);
                }
                if ui.button("↻ Reload & Verify").clicked() {
                    action = Some(PluginManagerAction::Reload);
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
                    action = Some(PluginManagerAction::SetDeveloperMode(dev_mode));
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
                        "Click \"Install Plugin Folder...\" to add a signed plugin directory containing plugin.toml + .wasm. Every plugin runs inside an isolated WebAssembly sandbox with zero filesystem or network access and strict CPU/memory limits.",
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
                        render_plugin_card(plugin, manager, card_bg, card_border, ui, &mut action);
                    }
                });
        });

    *open = keep_open;
    action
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
            // Title row
            ui.horizontal(|ui| {
                ui.label(RichText::new(&plugin.manifest.name).strong().size(14.0));
                ui.label(
                    RichText::new(format!("v{}", plugin.manifest.version))
                        .size(12.0)
                        .color(ui.visuals().weak_text_color()),
                );
                ui.label(RichText::new(format!("[{badge_text}]")).size(11.0).strong().color(badge_color));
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

            // Security warnings
            match &plugin.trust {
                TrustStatus::Tampered(reason) => {
                    ui.label(
                        RichText::new(format!("Blocked: {reason}"))
                            .size(11.5)
                            .color(red),
                    );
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

            // Requested capabilities
            if !plugin.manifest.capabilities.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Capabilities:").size(11.5).strong());
                    for cap in &plugin.manifest.capabilities {
                        let is_escalated = matches!(
                            &plugin.trust,
                            TrustStatus::CapabilityEscalation { added } if added.contains(cap)
                        );
                        let cap_color = if is_escalated { red } else { ui.visuals().text_color() };
                        ui.label(
                            RichText::new(format!("[{}]", cap.as_str()))
                                .size(11.0)
                                .monospace()
                                .color(cap_color),
                        )
                        .on_hover_text(format!("{} (Risk: {})", cap.description(), cap.risk().label()));
                    }
                });
            }

            ui.add_space(4.0);

            // Controls row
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

                // Quick-run command buttons when plugin is trusted and not in Safe Mode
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
