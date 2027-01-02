//! Toast layer: bottom-right toast stack shown above the status bar.

use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::app::AppShell;
use crate::ui::activity::drawer::{DRAWER_BOTTOM_GAP, DRAWER_HEADER_HEIGHT};
use crate::ui::components::icon_btn;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::{
    DANGER, DIVIDER, PRIMARY, STATUS_BAR_HEIGHT, SUCCESS, TEXT, TEXT_SECONDARY, WARNING, WHITE,
};

impl AppShell {
    /// Bottom-right toast stack. Returns an empty element when there is
    /// nothing to show.
    pub(crate) fn render_toast_layer(
        &self,
        viewport_height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.toasts.is_empty() {
            return div().into_any_element();
        }
        let view = cx.entity();
        let bottom = if self.log_console.open {
            STATUS_BAR_HEIGHT
                + DRAWER_BOTTOM_GAP
                + DRAWER_HEADER_HEIGHT
                + self.effective_drawer_height(viewport_height)
        } else {
            STATUS_BAR_HEIGHT
        } + 12.0;
        let toasts = self.toasts.items().iter().map(|toast| {
            let (icon, color) = match toast.kind {
                ToastKind::Success => (UiIcon::Success, SUCCESS),
                ToastKind::Info => (UiIcon::Info, PRIMARY),
                ToastKind::Warning => (UiIcon::Warning, WARNING),
                ToastKind::Error => (UiIcon::Error, DANGER),
            };
            let mut row = h_flex()
                .id(format!("toast-{}", toast.id))
                .min_h(px(56.))
                .py(px(10.))
                .px(px(16.))
                .gap(px(10.))
                .items_center()
                .rounded(px(12.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(DIVIDER))
                .shadow_md()
                .occlude()
                .child(
                    render_icon(icon, IconSlot::Navigation)
                        .flex_shrink_0()
                        .text_color(rgb(color)),
                )
                .child(
                    div()
                        .max_w(px(420.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT))
                        .child(toast.message.clone()),
                );
            if toast.closable {
                let view_close = view.clone();
                let id = toast.id;
                row = row.child(
                    icon_btn(
                        format!("toast-close-{id}"),
                        UiIcon::Close,
                        20.,
                        IconSlot::Custom(12.),
                        TEXT_SECONDARY,
                        0xF0F0F0,
                    )
                    .on_click(move |_, _window, cx| {
                        view_close.update(cx, |this, cx| this.dismiss_toast(id, cx));
                    }),
                );
            }
            row.into_any_element()
        });
        div()
            .absolute()
            .right(px(24.))
            .bottom(px(bottom))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .children(toasts)
            .into_any_element()
    }
}
