//! Font-family picker modal (Settings → 外观 → 界面字体 / 等宽字体).
//!
//! Each installed preset row previews its actual family
//! ("RFM 文件管理器 Aa 123"); unavailable presets are greyed and disabled
//! without install prompts. Only fonts that resolve directly through
//! DirectWrite are selectable; the
//! configured family is persisted and missing families fall back safely to
//! the probed default at startup.

use std::time::Instant;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::ui::components::{BtnKind, btn, modal_card, modal_layer};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// Which font role the picker is editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FontPickerKind {
    /// UI text (menus, buttons, file list).
    Ui,
    /// Monospace text (logs, paths, code blocks).
    Mono,
}

const PREVIEW_TEXT: &str = "RFM 文件管理器 Aa 123";

/// Persisted choice for a selected preset: picking the probed default stores
/// `None` so future default-font probing stays automatic.
fn stored_font_choice(default_family: &str, family: &'static str) -> Option<String> {
    if family == default_family {
        None
    } else {
        Some(family.to_string())
    }
}

impl AppShell {
    pub(crate) fn open_font_picker(&mut self, kind: FontPickerKind, cx: &mut Context<Self>) {
        self.font_picker = Some(kind);
        cx.notify();
    }

    pub(crate) fn close_font_picker(&mut self, cx: &mut Context<Self>) {
        if self.font_picker.take().is_some() {
            cx.notify();
        }
    }

    /// Applies and persists a selected preset family. Selecting the probed
    /// default stores `None` so future default-font probing stays automatic.
    pub(crate) fn select_font_family(
        &mut self,
        kind: FontPickerKind,
        family: &'static str,
        cx: &mut Context<Self>,
    ) {
        let installed = match kind {
            FontPickerKind::Ui => self
                .fonts
                .ui_presets
                .iter()
                .any(|(name, available)| *name == family && *available),
            FontPickerKind::Mono => self
                .fonts
                .mono_presets
                .iter()
                .any(|(name, available)| *name == family && *available),
        };
        if !installed {
            return;
        }
        let default_family = match kind {
            FontPickerKind::Ui => self.fonts.default_ui.clone(),
            FontPickerKind::Mono => self.fonts.default_mono.clone(),
        };
        let stored = stored_font_choice(&default_family, family);
        let result = self.settings.update(|settings| match kind {
            FontPickerKind::Ui => settings.ui_font_family = stored,
            FontPickerKind::Mono => settings.mono_font_family = stored,
        });
        if let Err(error) = result {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        match kind {
            FontPickerKind::Ui => self.fonts.ui_family = family.to_string(),
            FontPickerKind::Mono => self.fonts.mono_family = family.to_string(),
        }
        crate::theme::apply_font_families(cx, &self.fonts.ui_family, &self.fonts.mono_family);
        self.font_picker = None;
        cx.notify();
    }

    pub(crate) fn render_font_picker(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.font_picker?;
        let view = cx.entity();
        let (title, subtitle, presets, current) = match kind {
            FontPickerKind::Ui => (
                "选择界面字体",
                "用于菜单、按钮和文件列表",
                &self.fonts.ui_presets,
                &self.fonts.ui_family,
            ),
            FontPickerKind::Mono => (
                "选择等宽字体",
                "用于日志、路径和代码块",
                &self.fonts.mono_presets,
                &self.fonts.mono_family,
            ),
        };

        let close_view = view.clone();
        let header = h_flex()
            .w_full()
            .items_start()
            .justify_between()
            .px(px(24.))
            .pt(px(20.))
            .pb(px(12.))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(font_px(18.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(TEXT))
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(font_px(13.))
                            .line_height(font_px(18.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(subtitle),
                    ),
            )
            .child(
                div()
                    .id("font-picker-close")
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .occlude()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(0xF0F0F0)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| {
                        close_view.update(cx, |this, cx| this.close_font_picker(cx));
                    })
                    .child(
                        render_icon(UiIcon::Close, IconSlot::Inline)
                            .text_color(rgb(TEXT_SECONDARY)),
                    ),
            );

        let mut rows: Vec<AnyElement> = Vec::new();
        for &(family, installed) in presets {
            let selected = family == current;
            let name = h_flex()
                .items_center()
                .gap(px(8.))
                .flex_shrink_0()
                .when(installed, |el| el.font_family(family))
                .child(
                    div()
                        .text_size(font_px(14.))
                        .font_weight(if selected {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(if installed { TEXT } else { TEXT_DISABLED }))
                        .whitespace_nowrap()
                        .child(family),
                );
            let preview = div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .justify_end()
                .when(installed, |el| el.font_family(family))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(if installed {
                            TEXT_SECONDARY
                        } else {
                            TEXT_DISABLED
                        }))
                        .whitespace_nowrap()
                        .child(if installed { PREVIEW_TEXT } else { "" }),
                );
            let mut row = h_flex()
                .id(format!("font-picker-option-{family}"))
                .w_full()
                .h(px(44.))
                .px(px(12.))
                .gap(px(12.))
                .items_center()
                .rounded(px(10.))
                .when(selected && installed, |el| el.bg(rgb(0xF0F4F9)))
                .child(name)
                .child(preview)
                .when(selected && installed, |el| {
                    el.child(
                        render_icon(UiIcon::Check, IconSlot::Inline)
                            .flex_shrink_0()
                            .text_color(rgb(PRIMARY)),
                    )
                });
            if installed {
                let select_view = view.clone();
                row = row
                    .occlude()
                    .cursor_pointer()
                    .when(!selected, |el| el.hover(|s| s.bg(rgb(0xF5F7FA))))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, _, cx| {
                        select_view.update(cx, |this, cx| {
                            this.select_font_family(kind, family, cx);
                        });
                    });
            }
            rows.push(row.into_any_element());
        }
        let list = v_flex().w_full().px(px(12.)).gap(px(2.)).children(rows);

        let done_view = view.clone();
        let footer = h_flex()
            .w_full()
            .justify_end()
            .px(px(24.))
            .pt(px(8.))
            .pb(px(16.))
            .child(
                btn("font-picker-done", "关闭", BtnKind::Secondary, 32., 14.).on_click(
                    move |_, _, cx| {
                        done_view.update(cx, |this, cx| this.close_font_picker(cx));
                    },
                ),
            );

        let card = modal_card(560.)
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(header)
            .child(list)
            .child(footer);

        let backdrop_view = view;
        Some(
            modal_layer("font-picker-modal", true)
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    backdrop_view.update(cx, |this, cx| this.close_font_picker(cx));
                })
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::stored_font_choice;

    #[test]
    fn choosing_probed_default_keeps_automatic_font_selection() {
        assert_eq!(stored_font_choice("Segoe UI", "Segoe UI"), None);
        assert_eq!(
            stored_font_choice("Segoe UI", "Consolas"),
            Some("Consolas".to_string())
        );
    }
}
