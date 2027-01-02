//! Host-key modals: first-contact confirmation (06) and changed-key warning
//! (06b), US-104 / US-105.
//!
//! 06 (`HostKeyPromptKind::Unknown`, 560 px card): Lock icon + 确认主机指纹, the
//! endpoint sentence, the `SHA256:…` fingerprint in a grey mono box, the
//! "请与服务器管理员核对指纹后再继续。" note and 取消 / 信任并保存
//! (`HostKeyDecision::TrustAndSave`). 取消, the close X and Esc send `Cancel`.
//!
//! 06b (`HostKeyPromptKind::Changed`, 560 px card): red header strip with
//! TriangleAlert + 主机指纹已变更, the two-line explanation, a card comparing
//! `已保存` (grey) with `当前` (red) abbreviated fingerprints, "连接已中断。",
//! the admin hint and 更新指纹并继续 / 断开（推荐）. The update button needs two
//! clicks: the first only changes its label to 确认更新并继续 (armed state in
//! [`HostKeyState`]); the second sends `UpdateAndContinue`. 断开（推荐）, the
//! close X and Esc send `Cancel`.
//!
//! Default focus sits on the safe button (取消 / 断开（推荐）) so Enter always
//! cancels; the main window underneath is blocked by the modal layer.

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::ssh::HostKeyDecision;
use crate::ssh::HostKeyPromptKind;
use crate::ui::components::{BtnKind, btn, icon_btn, modal_layer};
use crate::ui::connection::state::{UpdatePress, abbreviate_fingerprint};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

impl AppShell {
    /// Primary button of the host-key modal: unknown → trust & save; changed →
    /// first click arms the confirmation, second click sends `UpdateAndContinue`.
    pub(crate) fn press_hostkey_primary(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.active.ui.host_key.as_mut() else {
            return;
        };
        if state.is_changed() {
            match state.press_primary() {
                UpdatePress::Armed => cx.notify(),
                UpdatePress::Confirmed => {
                    self.answer_host_key(HostKeyDecision::UpdateAndContinue, cx);
                }
            }
        } else {
            self.answer_host_key(HostKeyDecision::TrustAndSave, cx);
        }
    }

    /// Cancel / close / Esc / 断开（推荐）: sends `HostKeyDecision::Cancel`.
    pub(crate) fn cancel_host_key(&mut self, cx: &mut Context<Self>) {
        self.answer_host_key(HostKeyDecision::Cancel, cx);
    }

    /// Renders the host-key modal when the engine is waiting for an answer.
    pub(crate) fn render_hostkey_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active.hostkey_focus_pending {
            self.active.hostkey_focus_pending = false;
            if self.active.ui.host_key.is_some() {
                let handle = self.active.hostkey_focus.clone();
                window.on_next_frame(move |window, cx| window.focus(&handle, cx));
            }
        }

        let state = self.active.ui.host_key.as_ref()?;
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let prompt = &state.prompt;
        let endpoint = prompt.endpoint();

        if let HostKeyPromptKind::Changed {
            saved_fingerprint,
            current_fingerprint,
            ..
        } = &prompt.kind
        {
            return Some(self.render_hostkey_changed(
                window,
                cx,
                &view,
                &mono,
                &endpoint,
                saved_fingerprint,
                current_fingerprint,
                state.primary_label(),
            ));
        }

        // ---- 06: first contact (Unknown) ---------------------------------
        let view_close = view.clone();
        let close = icon_btn(
            "hostkey-close",
            UiIcon::Close,
            28.,
            IconSlot::Menu,
            TEXT_SECONDARY,
            0xF0F0F0,
        )
        .rounded(px(8.))
        .on_click(move |_, _window, cx| {
            view_close.update(cx, |this, cx| this.cancel_host_key(cx));
        });

        let header = h_flex()
            .items_center()
            .justify_between()
            .pt(px(18.))
            .px(px(24.))
            .h(px(44.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(render_icon(UiIcon::Lock, IconSlot::Navigation).text_color(rgb(PRIMARY)))
                    .child(
                        div()
                            .text_size(font_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("确认主机指纹"),
                    ),
            )
            .child(close);

        let fingerprint_box = h_flex()
            .items_center()
            .w_full()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(16.))
            .mt(px(7.))
            .rounded(px(9.))
            .bg(rgb(0xF2F6FB))
            .child(
                div()
                    .font_family(mono.clone())
                    .text_size(font_px(13.))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .truncate()
                    .child(prompt.fingerprint.clone()),
            );

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(24.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!("首次连接到 {endpoint}，无法验证服务器身份。")),
            )
            .child(
                div()
                    .mt(px(20.))
                    .text_size(font_px(12.))
                    .line_height(font_px(16.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("密钥指纹（SHA256）"),
            )
            .child(fingerprint_box)
            .child(
                div()
                    .mt(px(18.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("请与服务器管理员核对指纹后再继续。"),
            );

        let view_cancel = view.clone();
        let cancel = btn("hostkey-cancel", "取消", BtnKind::Secondary, 36., 20.)
            .min_w(px(84.))
            .text_size(font_px(14.))
            .font_weight(FontWeight::MEDIUM)
            .track_focus(&self.active.hostkey_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_host_key(cx);
                }
            }))
            .on_click(move |_, _window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_host_key(cx));
            });
        let view_trust = view.clone();
        let trust = btn("hostkey-trust", "信任并保存", BtnKind::Primary, 36., 20.)
            .min_w(px(84.))
            .text_size(font_px(14.))
            .font_weight(FontWeight::MEDIUM)
            .on_click(move |_, _window, cx| {
                view_trust.update(cx, |this, cx| this.press_hostkey_primary(cx));
            });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .pt(px(18.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(trust);

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .child(header)
            .child(body)
            .child(footer);

        Some(
            modal_layer("hostkey-modal", true)
                .child(card)
                .into_any_element(),
        )
    }

    /// 06b: changed host key warning.
    #[allow(clippy::too_many_arguments)]
    fn render_hostkey_changed(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
        view: &Entity<AppShell>,
        mono: &SharedString,
        endpoint: &str,
        saved_fingerprint: &str,
        current_fingerprint: &str,
        primary_label: &'static str,
    ) -> AnyElement {
        let view_close = view.clone();
        let close = icon_btn(
            "hostkey-close",
            UiIcon::Close,
            28.,
            IconSlot::Menu,
            0xA13A30,
            0xF5D2D4,
        )
        .rounded(px(8.))
        .on_click(move |_, _window, cx| {
            view_close.update(cx, |this, cx| this.cancel_host_key(cx));
        });

        let header = h_flex()
            .items_center()
            .justify_between()
            .w_full()
            .h(px(55.))
            .px(px(24.))
            .flex_shrink_0()
            .bg(rgb(DANGER_BG))
            .border_b_1()
            .border_color(rgb(0xF1B8B4))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        render_icon(UiIcon::Warning, IconSlot::Navigation).text_color(rgb(DANGER)),
                    )
                    .child(
                        div()
                            .text_size(font_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(DANGER))
                            .child("主机指纹已变更"),
                    ),
            )
            .child(close);

        let fp_label = |text: &'static str, color: u32| -> Div {
            div()
                .w(px(64.))
                .flex_shrink_0()
                .text_size(font_px(13.))
                .text_color(rgb(color))
                .child(text)
        };
        let fp_value = |text: String, color: u32| -> Div {
            div()
                .flex_1()
                .min_w_0()
                .font_family(mono.clone())
                .text_size(font_px(13.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .truncate()
                .child(text)
        };

        let compare_card = v_flex()
            .w_full()
            .mt(px(12.))
            .rounded(px(9.))
            .bg(rgb(SECONDARY_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(44.))
                    .pl(px(16.))
                    .pr(px(16.))
                    .child(fp_label("已保存", TEXT_SECONDARY))
                    .child(fp_value(abbreviate_fingerprint(saved_fingerprint), TEXT)),
            )
            .child(div().mx(px(16.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(44.))
                    .pl(px(16.))
                    .pr(px(16.))
                    .child(fp_label("当前", DANGER))
                    .child(fp_value(
                        abbreviate_fingerprint(current_fingerprint),
                        DANGER,
                    )),
            );

        let body = v_flex().w_full().px(px(24.)).child(
            div()
                .mt(px(24.))
                .text_size(font_px(14.))
                .line_height(font_px(23.))
                .text_color(rgb(TEXT))
                .child(format!(
                    "{endpoint} 的主机密钥与已保存记录不一致。这可能意味着服务器重装了系统，也可能存在中间人攻击。"
                )),
        )
        .child(compare_card)
        .child(
            h_flex()
                .items_center()
                .gap(px(6.))
                .mt(px(22.))
                .h(px(16.))
                .child(
                    render_icon(UiIcon::Error, IconSlot::Menu).text_color(rgb(DANGER)),
                )
                .child(
                    div()
                        .text_size(font_px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(DANGER))
                        .child("连接已中断。"),
                ),
        )
        .child(
            div()
                .mt(px(17.))
                .text_size(font_px(12.))
                .line_height(font_px(16.))
                .text_color(rgb(TEXT_SECONDARY))
                .child("如无法确认原因，请先断开连接并联系服务器管理员。"),
        );

        // "更新指纹并继续" → first click arms, label becomes "确认更新并继续".
        let view_update = view.clone();
        let update = btn(
            "hostkey-update",
            primary_label,
            BtnKind::DangerOutline,
            36.,
            20.,
        )
        .min_w(px(84.))
        .text_size(font_px(14.))
        .font_weight(FontWeight::MEDIUM)
        .on_click(move |_, _window, cx| {
            view_update.update(cx, |this, cx| this.press_hostkey_primary(cx));
        });

        // Default focused button: "断开（推荐）" (Enter = cancel).
        let view_disconnect = view.clone();
        let disconnect = btn(
            "hostkey-disconnect",
            "断开（推荐）",
            BtnKind::Primary,
            36.,
            20.,
        )
        .min_w(px(84.))
        .text_size(font_px(14.))
        .font_weight(FontWeight::MEDIUM)
        .track_focus(&self.active.hostkey_focus)
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                this.cancel_host_key(cx);
            }
        }))
        .on_click(move |_, _window, cx| {
            view_disconnect.update(cx, |this, cx| this.cancel_host_key(cx));
        });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .pt(px(18.))
            .pb(px(24.))
            .gap(px(8.))
            .child(update)
            .child(disconnect);

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(DANGER_BORDER))
            .rounded(px(18.))
            .shadow_lg()
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer);

        modal_layer("hostkey-modal", true)
            .child(card)
            .into_any_element()
    }
}
