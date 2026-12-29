use egui::{Color32, Stroke, Visuals};

use crate::session::AppTheme;

/// Harmonized semantic color palette for all custom-painted NotepadRS surfaces
/// (tab bar, editor gutters, large-file viewport, banners, cards, and markdown preview).
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub theme: AppTheme,
    pub tab_active_bg: Color32,
    pub tab_inactive_bg: Color32,
    pub tab_dragging_bg: Color32,
    pub tab_border: Color32,
    pub accent: Color32,
    pub split_accent: Color32,
    pub gutter_bg: Color32,
    pub gutter_border: Color32,
    pub gutter_text: Color32,
    pub gutter_active_text: Color32,
    pub gutter_active_bg: Color32,
    pub editor_bg: Color32,
    pub editor_text: Color32,
    pub bookmark: Color32,
    pub banner_bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub quote_bg: Color32,
    pub quote_bar: Color32,
}

impl ThemePalette {
    pub fn for_theme(theme: AppTheme) -> Self {
        match theme {
            AppTheme::Light => Self {
                theme,
                tab_active_bg: Color32::from_rgb(255, 255, 255),
                tab_inactive_bg: Color32::from_rgb(232, 235, 240),
                tab_dragging_bg: Color32::from_rgb(218, 228, 244),
                tab_border: Color32::from_rgb(198, 204, 214),
                accent: Color32::from_rgb(46, 139, 87),
                split_accent: Color32::from_rgb(45, 115, 200),
                gutter_bg: Color32::from_rgb(242, 244, 248),
                gutter_border: Color32::from_rgb(214, 218, 226),
                gutter_text: Color32::from_rgb(130, 138, 152),
                gutter_active_text: Color32::from_rgb(35, 42, 54),
                gutter_active_bg: Color32::from_rgb(226, 232, 242),
                editor_bg: Color32::from_rgb(252, 252, 254),
                editor_text: Color32::from_rgb(32, 36, 44),
                bookmark: Color32::from_rgb(56, 132, 224),
                banner_bg: Color32::from_rgb(255, 244, 214),
                card_bg: Color32::from_rgb(244, 246, 250),
                card_border: Color32::from_rgb(205, 212, 224),
                quote_bg: Color32::from_rgb(242, 245, 250),
                quote_bar: Color32::from_rgb(70, 130, 180),
            },
            AppTheme::Dark => Self {
                theme,
                tab_active_bg: Color32::from_rgb(38, 42, 52),
                tab_inactive_bg: Color32::from_rgb(26, 29, 36),
                tab_dragging_bg: Color32::from_rgb(52, 60, 76),
                tab_border: Color32::from_rgb(56, 62, 74),
                accent: Color32::from_rgb(92, 184, 116),
                split_accent: Color32::from_rgb(90, 155, 230),
                gutter_bg: Color32::from_rgb(28, 31, 38),
                gutter_border: Color32::from_rgb(48, 53, 64),
                gutter_text: Color32::from_rgb(112, 120, 138),
                gutter_active_text: Color32::from_rgb(225, 230, 240),
                gutter_active_bg: Color32::from_rgb(42, 47, 58),
                editor_bg: Color32::from_rgb(22, 24, 30),
                editor_text: Color32::from_rgb(220, 224, 232),
                bookmark: Color32::from_rgb(76, 154, 240),
                banner_bg: Color32::from_rgb(66, 52, 22),
                card_bg: Color32::from_rgb(30, 34, 42),
                card_border: Color32::from_rgb(54, 60, 72),
                quote_bg: Color32::from_rgb(32, 36, 46),
                quote_bar: Color32::from_rgb(90, 155, 210),
            },
            AppTheme::PureBlack => Self {
                theme,
                tab_active_bg: Color32::from_rgb(14, 15, 18),
                tab_inactive_bg: Color32::from_rgb(0, 0, 0),
                tab_dragging_bg: Color32::from_rgb(26, 28, 34),
                tab_border: Color32::from_rgb(38, 40, 48),
                accent: Color32::from_rgb(80, 204, 128),
                split_accent: Color32::from_rgb(96, 168, 255),
                gutter_bg: Color32::from_rgb(0, 0, 0),
                gutter_border: Color32::from_rgb(32, 34, 40),
                gutter_text: Color32::from_rgb(104, 108, 120),
                gutter_active_text: Color32::from_rgb(240, 242, 248),
                gutter_active_bg: Color32::from_rgb(18, 20, 24),
                editor_bg: Color32::from_rgb(0, 0, 0),
                editor_text: Color32::from_rgb(232, 235, 242),
                bookmark: Color32::from_rgb(88, 166, 255),
                banner_bg: Color32::from_rgb(44, 34, 10),
                card_bg: Color32::from_rgb(10, 10, 12),
                card_border: Color32::from_rgb(40, 42, 50),
                quote_bg: Color32::from_rgb(12, 13, 16),
                quote_bar: Color32::from_rgb(92, 168, 232),
            },
            AppTheme::AbyssBlue => Self {
                theme,
                tab_active_bg: Color32::from_rgb(14, 26, 56),
                tab_inactive_bg: Color32::from_rgb(6, 12, 28),
                tab_dragging_bg: Color32::from_rgb(24, 44, 90),
                tab_border: Color32::from_rgb(28, 48, 92),
                accent: Color32::from_rgb(92, 198, 255),
                split_accent: Color32::from_rgb(138, 168, 255),
                gutter_bg: Color32::from_rgb(5, 11, 26),
                gutter_border: Color32::from_rgb(24, 42, 82),
                gutter_text: Color32::from_rgb(98, 126, 176),
                gutter_active_text: Color32::from_rgb(220, 236, 255),
                gutter_active_bg: Color32::from_rgb(15, 29, 62),
                editor_bg: Color32::from_rgb(4, 9, 22),
                editor_text: Color32::from_rgb(210, 226, 250),
                bookmark: Color32::from_rgb(92, 198, 255),
                banner_bg: Color32::from_rgb(22, 42, 76),
                card_bg: Color32::from_rgb(9, 18, 40),
                card_border: Color32::from_rgb(30, 52, 98),
                quote_bg: Color32::from_rgb(11, 22, 48),
                quote_bar: Color32::from_rgb(92, 198, 255),
            },
        }
    }

    pub fn is_dark(self) -> bool {
        self.theme.is_dark()
    }
}

/// Builds complete `egui::Visuals` tailored to `theme`.
pub fn build_egui_visuals(theme: AppTheme) -> Visuals {
    match theme {
        AppTheme::Light => Visuals::light(),
        AppTheme::Dark => Visuals::dark(),
        AppTheme::PureBlack => {
            let mut v = Visuals::dark();
            v.override_text_color = Some(Color32::from_rgb(228, 231, 238));
            v.panel_fill = Color32::from_rgb(0, 0, 0);
            v.window_fill = Color32::from_rgb(7, 7, 9);
            v.extreme_bg_color = Color32::from_rgb(0, 0, 0);
            v.faint_bg_color = Color32::from_rgb(12, 12, 15);
            v.window_stroke = Stroke::new(1.0, Color32::from_rgb(44, 46, 54));
            v.hyperlink_color = Color32::from_rgb(96, 178, 255);
            v.selection.bg_fill = Color32::from_rgb(24, 68, 114);
            v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(110, 190, 255));

            v.widgets.noninteractive.bg_fill = Color32::from_rgb(0, 0, 0);
            v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(10, 10, 12);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(34, 36, 44));
            v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(190, 194, 206));

            v.widgets.inactive.bg_fill = Color32::from_rgb(16, 17, 21);
            v.widgets.inactive.weak_bg_fill = Color32::from_rgb(14, 15, 19);
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(42, 44, 52));
            v.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(218, 222, 232));

            v.widgets.hovered.bg_fill = Color32::from_rgb(26, 28, 35);
            v.widgets.hovered.weak_bg_fill = Color32::from_rgb(24, 26, 33);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(82, 88, 104));
            v.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::from_rgb(248, 250, 255));

            v.widgets.active.bg_fill = Color32::from_rgb(34, 38, 48);
            v.widgets.active.weak_bg_fill = Color32::from_rgb(30, 34, 44);
            v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(96, 178, 255));
            v.widgets.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);

            v.widgets.open.bg_fill = Color32::from_rgb(20, 22, 28);
            v.widgets.open.weak_bg_fill = Color32::from_rgb(18, 20, 25);
            v.widgets.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(66, 72, 88));
            v.widgets.open.fg_stroke = Stroke::new(1.0, Color32::from_rgb(240, 242, 248));
            v
        }
        AppTheme::AbyssBlue => {
            let mut v = Visuals::dark();
            v.override_text_color = Some(Color32::from_rgb(206, 222, 248));
            v.panel_fill = Color32::from_rgb(6, 12, 28);
            v.window_fill = Color32::from_rgb(10, 18, 40);
            v.extreme_bg_color = Color32::from_rgb(4, 9, 22);
            v.faint_bg_color = Color32::from_rgb(11, 21, 46);
            v.window_stroke = Stroke::new(1.0, Color32::from_rgb(32, 54, 102));
            v.hyperlink_color = Color32::from_rgb(102, 188, 255);
            v.selection.bg_fill = Color32::from_rgb(26, 66, 128);
            v.selection.stroke = Stroke::new(1.0, Color32::from_rgb(108, 194, 255));

            v.widgets.noninteractive.bg_fill = Color32::from_rgb(6, 12, 28);
            v.widgets.noninteractive.weak_bg_fill = Color32::from_rgb(9, 17, 38);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(26, 44, 84));
            v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(168, 192, 228));

            v.widgets.inactive.bg_fill = Color32::from_rgb(14, 26, 56);
            v.widgets.inactive.weak_bg_fill = Color32::from_rgb(12, 22, 48);
            v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(32, 54, 100));
            v.widgets.inactive.fg_stroke = Stroke::new(1.0, Color32::from_rgb(202, 220, 248));

            v.widgets.hovered.bg_fill = Color32::from_rgb(22, 40, 82);
            v.widgets.hovered.weak_bg_fill = Color32::from_rgb(20, 36, 74);
            v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(76, 134, 214));
            v.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::from_rgb(236, 246, 255));

            v.widgets.active.bg_fill = Color32::from_rgb(30, 56, 108);
            v.widgets.active.weak_bg_fill = Color32::from_rgb(26, 48, 96);
            v.widgets.active.bg_stroke = Stroke::new(1.0, Color32::from_rgb(102, 188, 255));
            v.widgets.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);

            v.widgets.open.bg_fill = Color32::from_rgb(16, 30, 64);
            v.widgets.open.weak_bg_fill = Color32::from_rgb(14, 26, 56);
            v.widgets.open.bg_stroke = Stroke::new(1.0, Color32::from_rgb(56, 98, 172));
            v.widgets.open.fg_stroke = Stroke::new(1.0, Color32::from_rgb(228, 240, 255));
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_distinct_visuals_and_palettes_for_all_themes() {
        let light = build_egui_visuals(AppTheme::Light);
        let dark = build_egui_visuals(AppTheme::Dark);
        let black = build_egui_visuals(AppTheme::PureBlack);
        let abyss = build_egui_visuals(AppTheme::AbyssBlue);

        assert!(!light.dark_mode);
        assert!(dark.dark_mode);
        assert!(black.dark_mode);
        assert!(abyss.dark_mode);

        // Midnight Oblivion uses true #000000 OLED backgrounds.
        assert_eq!(black.panel_fill, Color32::BLACK);
        assert_eq!(black.extreme_bg_color, Color32::BLACK);
        assert_eq!(
            ThemePalette::for_theme(AppTheme::PureBlack).editor_bg,
            Color32::BLACK
        );

        // Abyssal Bliss uses deep navy blue tones (blue channel strictly dominant).
        assert!(abyss.panel_fill.b() > abyss.panel_fill.r() * 3);
        assert!(abyss.extreme_bg_color.b() > abyss.extreme_bg_color.r() * 3);
        let abyss_pal = ThemePalette::for_theme(AppTheme::AbyssBlue);
        assert!(abyss_pal.editor_bg.b() > abyss_pal.editor_bg.g());
        assert_ne!(abyss.panel_fill, dark.panel_fill);
        assert_ne!(abyss.panel_fill, black.panel_fill);
    }
}
